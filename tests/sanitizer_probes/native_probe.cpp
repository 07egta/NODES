// Negative controls only. This C++ file is compiled separately by
// scripts/run_sanitizer_probe.sh and is never linked into NODES.
#include <atomic>
#include <cstdint>
#include <cstdlib>
#include <thread>

#if defined(NODES_PROBE_ADDRESS)
extern "C" void nodes_native_probe() {
    auto* bytes = static_cast<volatile std::uint8_t*>(std::malloc(16));
    if (bytes == nullptr) {
        std::abort();
    }

    // Intentional one-byte heap buffer overflow across the Rust/C++ boundary.
    bytes[16] = 0x42;
}
#elif defined(NODES_PROBE_LEAK)
extern "C" void nodes_native_probe() {
    auto* bytes = static_cast<volatile std::uint8_t*>(std::malloc(64 * 1024));
    if (bytes == nullptr) {
        std::abort();
    }

    bytes[0] = 0x42;
    // Intentional leak: the allocation is not freed and the pointer is lost.
}
#elif defined(NODES_PROBE_THREAD)
namespace {
volatile std::uint64_t shared_value = 0;
}

extern "C" void nodes_native_probe() {
    std::atomic<unsigned> ready{0};
    std::atomic<bool> start{false};

    auto writer = [&](std::uint64_t seed) {
        ready.fetch_add(1, std::memory_order_relaxed);
        while (!start.load(std::memory_order_acquire)) {
            std::this_thread::yield();
        }

        for (std::uint64_t value = 0; value < 100'000; ++value) {
            // Intentional race: only the start gate is synchronized.
            shared_value = seed + value;
        }
    };

    std::thread first(writer, 1);
    std::thread second(writer, 2);

    while (ready.load(std::memory_order_relaxed) != 2) {
        std::this_thread::yield();
    }
    start.store(true, std::memory_order_release);

    first.join();
    second.join();
}
#else
#error "Select exactly one NODES_PROBE_* sanitizer fixture"
#endif
