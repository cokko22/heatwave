// A C++ exception thrown by code of another program's (a proxy DLL that
// answers NGX, as DLSS Enabler) through a call of the layer's ends the
// process: Rust cannot catch it. `larp_cpp_guard` runs `f(ctx)` (a Rust
// function of the "C-unwind" ABI, whose calls into that code are of that
// ABI too) inside a try, and gives back what was thrown instead.
#include <cstddef>
#include <cstring>
#include <exception>

static void copy_what(char* what, size_t len, const char* text) {
    if (what == nullptr || len == 0) {
        return;
    }
    std::strncpy(what, text != nullptr ? text : "", len - 1);
    what[len - 1] = '\0';
}

// 0: `f` returned; 1: it threw a std::exception (its what() in `what`);
// 2: it threw something else.
extern "C" int larp_cpp_guard(void (*f)(void*), void* ctx, char* what, size_t len) {
    try {
        f(ctx);
        return 0;
    } catch (const std::exception& e) {
        copy_what(what, len, e.what());
        return 1;
    } catch (...) {
        copy_what(what, len, "an exception that is no std::exception");
        return 2;
    }
}

#include <stdexcept>

// For the guard's test (`dlss.rs`): throws as a proxy's code would.
extern "C" void larp_cpp_throw_for_test() {
    throw std::runtime_error("thrown for the guard's test");
}
