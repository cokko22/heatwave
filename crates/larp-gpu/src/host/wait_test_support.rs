use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use super::*;

pub(crate) struct QueueGate(ID3D12Fence, Sender<()>);

impl QueueGate {
    pub(crate) fn new(host: &Host, queue: usize, timeout: Duration) -> Self {
        let fence: ID3D12Fence =
            unsafe { host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap();
        crate::joinsends::flush(queue);
        unsafe { host.queues[queue].Wait(&fence, 1) }.unwrap();
        let (cancel, stopped) = channel();
        let watchdog_fence = fence.clone();
        // Keep a synchronous submission from hanging the suite if it
        // incorrectly waits for this queue before the test can resume it.
        std::thread::spawn(move || {
            if stopped.recv_timeout(timeout).is_err() {
                let _ = unsafe { watchdog_fence.Signal(1) };
            }
        });
        Self(fence, cancel)
    }

    pub(crate) fn is_closed(&self) -> bool {
        unsafe { self.0.GetCompletedValue() == 0 }
    }
}

impl Drop for QueueGate {
    fn drop(&mut self) {
        let result = unsafe { self.0.Signal(1) };
        let _ = self.1.send(());
        if !std::thread::panicking() {
            result.expect("release the host queue gate");
        }
    }
}

#[derive(Debug)]
pub(crate) struct QueueState {
    pub signalled: u64,
    pub completed: u64,
    pub waited_for_other: u64,
}

pub(crate) fn queue_state(host: &Host, queue: usize) -> QueueState {
    QueueState {
        signalled: host.signalled[queue].load(Ordering::Acquire),
        completed: unsafe { host.fences[queue].GetCompletedValue() },
        waited_for_other: host.waited.lock().unwrap_or_else(|e| e.into_inner())[queue],
    }
}

pub(crate) fn adapter_name(host: &Host) -> String {
    let adapter = host
        .adapter
        .as_ref()
        .expect("identify the test's D3D12 adapter");
    let description = unsafe { adapter.GetDesc1() }.expect("describe the test's D3D12 adapter");
    String::from_utf16_lossy(&description.Description)
        .trim_end_matches('\0')
        .to_owned()
}

/// `value`, on its way up as the uploads of the next submission are ([`Host::head`]): where the card
/// writes it.
pub(crate) fn upload_ahead(host: &Host, value: u32) -> &'static std::sync::atomic::AtomicU32 {
    let _submitting = host.submitted.lock().unwrap_or_else(|e| e.into_inner());
    let (from, data) = host.shared_buffer(Pool::Upload, 4096).unwrap();
    let (to, read) = host.shared_buffer(Pool::ReadBack, 4096).unwrap();
    let (lease, list) = host.small_list().unwrap();
    // SAFETY: live mapped buffers, the one written kept for good; an open list.
    unsafe {
        data.cast::<u32>().write(value);
        list.CopyBufferRegion(&to, 0, &from, 0, 4);
        list.Close().unwrap();
    }
    host.head(vec![Some(list.cast().unwrap())]);
    keep_small(started() + 1, (lease, list), Vec::new());
    std::mem::forget((from, to));
    // SAFETY: as above.
    unsafe { &*read.cast() }
}
