// FFI entry point for the isolated C++ sanitizer negative control.
unsafe extern "C" {
    fn nodes_native_probe();
}

fn main() {
    // The C++ function intentionally triggers the selected sanitizer diagnostic.
    unsafe {
        nodes_native_probe();
    }
}
