use std::mem::transmute;
use std::ptr::null;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_LIST_TYPE_COMPUTE, D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_QUEUE_DESC,
    D3D12_COMPARISON_FUNC_EQUAL,
};

use super::{
    ALLOCATOR_IIDS, LIST_FUNCTIONS, LIST_IIDS, List, NEWER_LIST_FUNCTIONS, Object, PAGEABLE_IIDS,
    S_OK, This, Written, create_allocator, defer_write, new_list,
};
use crate::host::wait_test_support::{QueueGate, adapter_name, queue_state, upload_ahead};
use crate::host::{Host, host, late};
use crate::queue::{Releaser, release_held};
use crate::queues::{COMPUTE, GRAPHICS, for_kind};

const DIRECT: u32 = D3D12_COMMAND_LIST_TYPE_DIRECT.0 as u32;
const COMPUTE_KIND: u32 = D3D12_COMMAND_LIST_TYPE_COMPUTE.0 as u32;
const EQUAL: u32 = D3D12_COMPARISON_FUNC_EQUAL.0 as u32;
const TIMEOUT: Duration = Duration::from_secs(5);

/// The card's queues are one for the process, and these tests count what is sent to them: one at a time.
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

struct GuestObject(This);

impl GuestObject {
    fn slot(&self, index: usize) -> *const () {
        // All object pointers are live, and the test names slots in the
        // applicable guest interface table.
        unsafe { *(*self.0).table().add(index) }
    }
}

impl Drop for GuestObject {
    fn drop(&mut self) {
        let release: extern "system" fn(This) -> u32 = unsafe { transmute(self.slot(2)) };
        release(self.0);
    }
}

fn queue(kind: u32) -> GuestObject {
    let desc = D3D12_COMMAND_QUEUE_DESC {
        Type: if kind == COMPUTE_KIND {
            D3D12_COMMAND_LIST_TYPE_COMPUTE
        } else {
            D3D12_COMMAND_LIST_TYPE_DIRECT
        },
        ..Default::default()
    };
    let mut result = null();
    assert_eq!(
        crate::queue::create(
            null(),
            (&raw const desc).cast(),
            &PAGEABLE_IIDS[0],
            &mut result,
        ),
        S_OK
    );
    GuestObject(result)
}

fn list(kind: u32, newer: bool) -> GuestObject {
    let mut allocator = null();
    assert_eq!(
        create_allocator(null(), kind, &ALLOCATOR_IIDS[0], &mut allocator),
        S_OK
    );
    let allocator = GuestObject(allocator);
    let mut result = null();
    assert_eq!(
        new_list(kind, allocator.0, null(), &LIST_IIDS[0], &mut result),
        S_OK
    );
    // Select the guest interface independently of the global title profile.
    // The test owns the only reference and restores its count below.
    unsafe {
        // (With `LARP_DEFER_LISTS=1` the tables whose methods write the calls down: the whole way of
        // a list translated by another thread is under test then.)
        (*result.cast_mut().cast::<List>()).object = Object::new(match (super::thin_on(), newer) {
            (false, true) => &NEWER_LIST_FUNCTIONS,
            (false, false) => &LIST_FUNCTIONS,
            (true, true) => &super::NEWER_THIN_FUNCTIONS,
            (true, false) => &super::THIN_FUNCTIONS,
        });
    }
    crate::object::add_ref(result);
    assert!(super::host_list(result).is_some());
    GuestObject(result)
}

/// Closes `list` as the title does, by its own table (the calls written down have another `Close`).
fn close(list: &GuestObject) -> i32 {
    let close: extern "system" fn(This) -> i32 = unsafe { transmute(list.slot(9)) };
    close(list.0)
}

fn submit(queue: &GuestObject, list: &GuestObject) {
    assert_eq!(close(list), S_OK);
    let execute: extern "system" fn(This, u32, *const This) = unsafe { transmute(queue.slot(10)) };
    execute(queue.0, 1, &list.0);
}

struct GuestWords {
    word: AtomicU64,
    count: AtomicU64,
}

impl GuestWords {
    const fn new(word: u64) -> Self {
        Self {
            word: AtomicU64::new(word),
            count: AtomicU64::new(0),
        }
    }

    fn address(&self) -> u64 {
        self.word.as_ptr() as u64
    }

    fn count(&self) -> u64 {
        self.count.load(Ordering::Acquire)
    }

    fn increment_after(&'static self, list: &GuestObject) {
        static ONE: u64 = 1;
        defer_write(
            list.0,
            self.count.as_ptr() as u64,
            Written::Add((&raw const ONE) as usize),
            8,
        );
    }
}

fn submit_wait32(queue: &GuestObject, newer: bool, words: &'static GuestWords, mask: u32) {
    let list = list(DIRECT, newer);
    let wait: extern "system" fn(This, u64, u32, u32, u32, u32) =
        unsafe { transmute(list.slot(if newer { 73 } else { 71 })) };
    wait(list.0, words.address(), EQUAL, 1, mask, 0);
    words.increment_after(&list);
    submit(queue, &list);
}

fn pump() {
    release_held(false, Releaser::Queue);
}

fn check_runs_once(host: &Host, words: &GuestWords, case: &str) {
    let deadline = Instant::now() + TIMEOUT;
    while words.count() == 0 && Instant::now() < deadline {
        pump();
        sleep(Duration::from_millis(1));
    }
    assert_eq!(words.count(), 1, "{case}");
    let signalled = queue_state(host, GRAPHICS).signalled;
    pump();
    assert_eq!(
        queue_state(host, GRAPHICS).signalled,
        signalled,
        "{case}: repeat poll"
    );
    assert_eq!(words.count(), 1, "{case}: repeat poll");
    println!("{case}: guest counter 1 after the command and after a repeat poll");
}

fn check_held(host: &Host, words: &GuestWords, signalled: u64, case: &str) {
    pump();
    assert_eq!(words.count(), 0, "{case}");
    assert_eq!(
        queue_state(host, GRAPHICS).signalled,
        signalled,
        "{case}: consumer submitted"
    );
    println!("{case}: guest counter 0 after processing ready work");
}

fn check_gpu_producer(host: &Host, consumer: &GuestObject) {
    // The relay can retain these addresses until completion, including
    // when an assertion fails on the test thread.
    static WORDS: GuestWords = GuestWords::new(0x0001_0000);

    let producer = queue(COMPUTE_KIND);
    let producer_list = list(COMPUTE_KIND, false);
    let graphics_before = queue_state(host, GRAPHICS).signalled;
    submit_wait32(consumer, false, &WORDS, 0xffff);
    check_held(
        host,
        &WORDS,
        graphics_before,
        "cross-queue wait before the producer",
    );

    let write: extern "system" fn(This, u64, u32, u32, u32) =
        unsafe { transmute(producer_list.slot(69)) };
    write(producer_list.0, WORDS.address(), 0x1234_0001, 0, 0);

    let compute_before = queue_state(host, COMPUTE).signalled;
    let gate = QueueGate::new(host, COMPUTE, TIMEOUT);
    submit(&producer, &producer_list);

    let compute = queue_state(host, COMPUTE);
    let graphics = queue_state(host, GRAPHICS);
    assert!(
        compute.signalled > compute_before,
        "producer was not submitted"
    );
    assert!(
        graphics.signalled > graphics_before,
        "pending masked write did not release the consumer"
    );
    assert!(
        compute_before < graphics.waited_for_other
            && graphics.waited_for_other <= compute.signalled,
        "consumer did not wait for the producer's fence: {compute:?}, {graphics:?}",
    );
    assert!(
        compute.completed < graphics.waited_for_other,
        "producer finished before the gate opened"
    );
    assert!(
        graphics.completed < graphics.signalled,
        "consumer finished while the gate was closed"
    );
    assert_eq!(WORDS.count(), 0, "consumer ran while the gate was closed");
    assert!(
        gate.is_closed(),
        "the test gate timed out during submission"
    );
    println!(
        "cross-queue wait: producer and consumer submitted, guest counter 0 with producer held"
    );

    drop(gate);
    check_runs_once(host, &WORDS, "cross-queue wait after producer completion");
}

#[test]
#[ignore = "requires a D3D12 adapter with enhanced barriers and two host queues"]
fn wait32_mask_on_guest_queues() {
    let _alone = alone();
    let host = host().expect("a D3D12 device with enhanced barriers");
    println!("D3D12 adapter: {}", adapter_name(host));
    assert!(late(), "test requires deferred submissions");
    assert_eq!(
        for_kind(COMPUTE_KIND),
        COMPUTE,
        "test requires separate host queues"
    );
    let consumer = queue(DIRECT);

    static LEGACY: GuestWords = GuestWords::new(0xabcd_0001);
    static NEWER: GuestWords = GuestWords::new(0xabcd_0001);
    submit_wait32(&consumer, false, &LEGACY, 0xffff);
    check_runs_once(host, &LEGACY, "legacy table masked EQUAL");
    submit_wait32(&consumer, true, &NEWER, 0xffff);
    check_runs_once(host, &NEWER, "newer table masked EQUAL");

    static CPU_PUBLISHED: GuestWords = GuestWords::new(0x0001_0000);
    let before = queue_state(host, GRAPHICS).signalled;
    submit_wait32(&consumer, false, &CPU_PUBLISHED, 0xffff);
    check_held(
        host,
        &CPU_PUBLISHED,
        before,
        "masked EQUAL with only high bits set",
    );
    CPU_PUBLISHED.word.store(0x1234_0001, Ordering::Release);
    check_runs_once(host, &CPU_PUBLISHED, "masked EQUAL after CPU publication");

    static WIDE: GuestWords = GuestWords::new(0x0000_0002_0000_0001);
    let wide_list = list(DIRECT, false);
    let wait: extern "system" fn(This, u64, u32, u64, u32) =
        unsafe { transmute(wide_list.slot(72)) };
    let reference = 0x0000_0001_0000_0001;
    wait(wide_list.0, WIDE.address(), EQUAL, reference, 0);
    WIDE.increment_after(&wide_list);
    let before = queue_state(host, GRAPHICS).signalled;
    submit(&consumer, &wide_list);
    check_held(host, &WIDE, before, "64-bit EQUAL with differing high bits");
    WIDE.word.store(reference, Ordering::Release);
    check_runs_once(host, &WIDE, "64-bit EQUAL after exact CPU publication");

    check_gpu_producer(host, &consumer);

    static ZERO_MASK: GuestWords = GuestWords::new(0xffff_ffff);
    let before = queue_state(host, GRAPHICS).signalled;
    submit_wait32(&consumer, false, &ZERO_MASK, 0);
    check_held(
        host,
        &ZERO_MASK,
        before,
        "zero mask with a nonzero reference",
    );
}

/// A list whose wait is met already goes to the card in one submission while the card is behind, and
/// in two while it is not; the values written come out the same.
#[test]
#[ignore = "requires a D3D12 adapter"]
fn parts_with_met_waits_go_together_behind_other_work() {
    let _alone = alone();
    static NAMED: GuestWords = GuestWords::new(1);
    static MET: GuestWords = GuestWords::new(1);
    static ALONE: GuestWords = GuestWords::new(1);
    static AHEAD: GuestWords = GuestWords::new(1);
    let host = host().expect("a D3D12 device");
    assert!(late(), "test requires deferred submissions");
    let direct = queue(DIRECT);
    let quiet = || {
        let deadline = Instant::now() + TIMEOUT;
        while queue_state(host, GRAPHICS).completed < queue_state(host, GRAPHICS).signalled && Instant::now() < deadline {
            sleep(Duration::from_millis(1));
        }
    };
    // A wait has named the word, so that a list ends at a write of it.
    submit_wait32(&direct, false, &NAMED, u32::MAX);
    check_runs_once(host, &NAMED, "the wait that names the word");
    let cut = |words: &'static GuestWords, value: u32| {
        let cut = list(DIRECT, false);
        let write: extern "system" fn(This, u64, u32, u32, u32) = unsafe { transmute(cut.slot(69)) };
        write(cut.0, NAMED.address(), value, 0, 0);
        let wait: extern "system" fn(This, u64, u32, u32, u32, u32) = unsafe { transmute(cut.slot(71)) };
        wait(cut.0, words.address(), EQUAL, 1, u32::MAX, 0);
        words.increment_after(&cut);
        submit(&direct, &cut);
    };
    quiet();
    crate::host::sendprep::joined();
    cut(&ALONE, 2);
    check_runs_once(host, &ALONE, "with the card idle");
    assert_eq!(crate::host::sendprep::joined(), [0, 0], "the card had nothing to run");
    quiet();
    let gate = QueueGate::new(host, GRAPHICS, TIMEOUT);
    for _ in 0..3 {
        let before = list(DIRECT, false);
        AHEAD.increment_after(&before);
        submit(&direct, &before);
    }
    cut(&MET, 3);
    // (With the title's compute work on a queue of its own the write, which only the graphics queue waits
    // for, has no end of its own: it counts with its submission, so nothing may join that.)
    let ended = !crate::queues::async_compute() || crate::host::value_groups();
    let joined = if ended { [1, 0] } else { [0, 1] };
    assert_eq!(crate::host::sendprep::joined(), joined, "behind other work the parts go together");
    assert_eq!(MET.count(), 0, "nothing runs with the gate closed");
    drop(gate);
    check_runs_once(host, &MET, "behind other work");
    assert_eq!(NAMED.word.load(Ordering::Acquire), 3, "the first part's write");
    assert_eq!(AHEAD.count(), 3, "what was ahead ran");
}

/// A compute submission that takes uploads along has not finished before they have run on the graphics
/// queue, though its lists may wait for nothing there: what the uploads read is let go by its number.
#[test]
#[ignore = "requires a D3D12 adapter"]
fn uploads_ahead_of_compute_work_run_before_it_counts_as_finished() {
    let _alone = alone();
    static RAN: GuestWords = GuestWords::new(1);
    let host = host().expect("a D3D12 device");
    let compute = queue(COMPUTE_KIND);
    for round in 1..=8u32 {
        let gate = QueueGate::new(host, GRAPHICS, TIMEOUT);
        let up = upload_ahead(host, round);
        let work = list(COMPUTE_KIND, false);
        RAN.increment_after(&work);
        let before = crate::host::started();
        submit(&compute, &work);
        let number = crate::host::started();
        assert!(number > before, "nothing was submitted");
        sleep(Duration::from_millis(40));
        assert!(gate.is_closed(), "the test gate timed out");
        assert!(crate::host::finished() < number, "round {round}: finished with its uploads not run");
        assert_ne!(up.load(Ordering::Acquire), round, "the upload ran past the gate");
        drop(gate);
        let deadline = Instant::now() + TIMEOUT;
        while crate::host::finished() < number && Instant::now() < deadline {
            pump();
            sleep(Duration::from_millis(1));
        }
        assert!(crate::host::finished() >= number, "round {round}: never finished");
        assert_eq!(up.load(Ordering::Acquire), round, "finished, and the upload not there");
    }
    assert_eq!(RAN.count(), 8, "every list ran once");
}

/// Each list's scratch is on the card before the list runs, whichever thread made the list that takes
/// it up, with lists of several submissions on their way at once.
#[test]
#[ignore = "requires a D3D12 adapter; LARP_SCRATCH_ON_CARD=1"]
fn scratch_is_up_before_its_list_runs() {
    use windows::Win32::Graphics::Direct3D12::ID3D12Resource;
    static RAN: GuestWords = GuestWords::new(0);
    const LISTS: usize = 4;
    const WORDS: usize = 512;
    let _alone = alone();
    let host = host().expect("a D3D12 device");
    assert!(late(), "test requires deferred submissions");
    let direct = queue(DIRECT);
    let bytes = (LISTS * WORDS * 4) as u64;
    let mut wrong = 0;
    for round in 0..60u32 {
        let mut backs: Vec<(ID3D12Resource, *mut u8, u32)> = Vec::new();
        for submission in 0..6u32 {
            let seed = round * 6 + submission + 1;
            let (back, data) = host.shared_buffer(crate::hostmem::Pool::ReadBack, bytes).expect("a read-back buffer");
            let lists: Vec<GuestObject> = (0..LISTS).map(|_| list(DIRECT, false)).collect();
            for (n, l) in lists.iter().enumerate() {
                let recorded = super::host_list(l.0).expect("its host list");
                // (Several pieces, so that a list has more than its first.)
                for part in 0..4 {
                    let words = WORDS / 4;
                    let (buffer, offset, _, to) = recorded.scratch_view(words as u64 * 4).expect("scratch");
                    for w in 0..words {
                        // SAFETY: the piece's mapping, `words` long.
                        unsafe { to.cast::<u32>().add(w).write_unaligned(seed << 16 | (n * WORDS + part * words + w) as u32) };
                    }
                    let at = ((n * WORDS + part * words) * 4) as u64;
                    // SAFETY: an open list and live buffers.
                    unsafe { recorded.list.CopyBufferRegion(&back, at, &*buffer, offset, words as u64 * 4) };
                }
                // (Written there by the CPU itself with `LARP_REBAR=1`, with no copy.)
                assert!(
                    crate::drivername::uploads_moved() || !recorded.scratch_copies().is_empty(),
                    "its scratch is on the card, or this shows nothing"
                );
                // (Work the layer knows of: a list with none is left out.)
                RAN.increment_after(l);
                assert_eq!(close(l), S_OK);
            }
            let raw: Vec<This> = lists.iter().map(|l| l.0).collect();
            let execute: extern "system" fn(This, u32, *const This) = unsafe { transmute(direct.slot(10)) };
            execute(direct.0, raw.len() as u32, raw.as_ptr());
            backs.push((back, data, seed));
        }
        let deadline = Instant::now() + TIMEOUT;
        while queue_state(host, GRAPHICS).completed < queue_state(host, GRAPHICS).signalled && Instant::now() < deadline {
            sleep(Duration::from_millis(1));
        }
        for (_, data, seed) in &backs {
            for w in 0..LISTS * WORDS {
                // SAFETY: the read-back buffer's mapping; the copies into it have run.
                let got = unsafe { data.cast::<u32>().add(w).read_unaligned() };
                wrong += usize::from(got != seed << 16 | w as u32);
            }
        }
    }
    assert_eq!(wrong, 0, "words of {}", 60 * 6 * LISTS * WORDS);
}

#[test]
fn masks_the_observed_word_only() {
    let word = 0x0000_0002_ABCD_0001_u64;
    use super::ValueWait;

    let wait = ValueWait {
        address: std::ptr::from_ref(&word) as u64,
        comparison: 3,
        reference: 1,
        mask: Some(0xffff),
    };
    assert!(wait.met());
    assert!(wait.holds_for(word));

    let unmasked_reference = ValueWait {
        reference: 0xABCD_0001,
        ..wait
    };
    assert!(!unmasked_reference.met());
    assert!(!unmasked_reference.holds_for(word));

    let zero_mask = ValueWait {
        mask: Some(0),
        ..wait
    };
    assert!(!zero_mask.holds_for(u64::MAX));
    let zero_reference = ValueWait {
        reference: 0,
        ..zero_mask
    };
    assert!(zero_reference.holds_for(u64::MAX));
}

/// Several lists of one submission run once each, in their order, whether their front goes to the card
/// ahead of the rest or not (`LARP_FRONT_FIRST=always` with `LARP_DEFER_LISTS=1`: it does each time).
#[test]
#[ignore = "requires a D3D12 adapter"]
fn a_front_sent_ahead_keeps_the_lists_order() {
    let _alone = alone();
    const LISTS: usize = 5;
    static LAST: GuestWords = GuestWords::new(0);
    let host = host().expect("a D3D12 device");
    assert!(late(), "test requires deferred submissions");
    let direct = queue(DIRECT);
    let fronts = super::thin::fronts();
    let mut rounds = 0;
    for round in 1..=40u32 {
        let made: Vec<GuestObject> = (0..LISTS as u32)
            .map(|i| {
                let one = list(DIRECT, false);
                let write: extern "system" fn(This, u64, u32, u32, u32) = unsafe { transmute(one.slot(69)) };
                write(one.0, LAST.address(), round * 100 + i, 0, 0);
                LAST.increment_after(&one);
                assert_eq!(close(&one), S_OK);
                one
            })
            .collect();
        let raw: Vec<This> = made.iter().map(|l| l.0).collect();
        let execute: extern "system" fn(This, u32, *const This) = unsafe { transmute(direct.slot(10)) };
        execute(direct.0, LISTS as u32, raw.as_ptr());
        let deadline = Instant::now() + TIMEOUT;
        while LAST.count() < u64::from(round) * LISTS as u64 && Instant::now() < deadline {
            pump();
            sleep(Duration::from_millis(1));
        }
        assert_eq!(LAST.count(), u64::from(round) * LISTS as u64, "round {round}: each ran once");
        assert_eq!(LAST.word.load(Ordering::Acquire) as u32, round * 100 + LISTS as u32 - 1, "round {round}: the last list's value stands");
        rounds += 1;
    }
    assert!(unsafe { host.device.GetDeviceRemovedReason() }.is_ok());
    if super::thin_on() && super::thin_front_always() {
        assert!(super::thin::fronts() - fronts >= rounds, "each submission's front went ahead");
    }
}
