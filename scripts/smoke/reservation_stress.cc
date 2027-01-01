// Stress test for the emulator's lwarx/stwcx. scheme (patch P35). Copies the scheme of EmitReservedStoreHelper and
// AwaitReserveGranule; change both together. Exits 1 when a thread that announces itself is missed.
//
//   clang++ --target=aarch64-linux-android31 -march=armv8.2-a -O2 -static-libstdc++ reservation_stress.cc -o rs
//   adb push rs /data/local/tmp/ && adb shell "taskset 1f0 /data/local/tmp/rs 5000000"   # mask: fast cores
//
// A: X = 1; sync; lwarx/stwcx. L unchanged.   B: lwarx L; read X; stwcx. L = new.
// If A's store succeeds on the old L it precedes B's, so a successful B must have read X == 1.
// "check" only checks the reservation. It is unsound and must show misses, or the run was too short to prove anything.
#include <atomic>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <thread>

using A32 = std::atomic<uint32_t>;
struct alignas(128) Cell { A32 v{0}; };
struct Reservation { uint32_t generation, value; };
enum class SameValue { kPublish, kCheck };

static Reservation Lwarx(A32& granule, A32& word) {
  uint32_t g;
  while ((g = granule.load(std::memory_order_acquire)) & 1) {
  }
  return {g, word.load(std::memory_order_relaxed)};
}

static bool Stwcx(SameValue scheme, A32& granule, A32& word, Reservation r, uint32_t value) {
  uint32_t expected = r.generation;
  if (value == r.value) {
    if (word.load(std::memory_order_acquire) != r.value) return false;
    if (scheme == SameValue::kCheck) return granule.load(std::memory_order_relaxed) == r.generation;
    return granule.compare_exchange_strong(expected, r.generation + 2);
  }
  if (!granule.compare_exchange_strong(expected, r.generation + 1)) return false;
  uint32_t old = r.value;
  const bool stored = word.compare_exchange_strong(old, value);
  granule.store(r.generation + 2, std::memory_order_release);
  return stored;
}

static void Delay(uint32_t n) {
  for (volatile uint32_t i = n; i; i = i - 1) {
  }
}

static uint32_t CountMissed(SameValue scheme, uint32_t rounds) {
  static Cell word, granule, announced, start, done;
  word.v = granule.v = announced.v = start.v = done.v = 0;
  enum : uint32_t { kFailed, kSaw, kMissed };
  uint32_t result = kFailed, missed = 0;
  std::thread waker([&] {
    for (uint32_t i = 1; i <= rounds; ++i) {
      while (start.v.load(std::memory_order_acquire) != i) {
      }
      Delay(i * 7 % 23);
      const Reservation r = Lwarx(granule.v, word.v);
      const uint32_t x = announced.v.load(std::memory_order_acquire);
      result = !Stwcx(scheme, granule.v, word.v, r, r.value + 1) ? kFailed : x ? kSaw : kMissed;
      done.v.store(i, std::memory_order_release);
    }
  });
  for (uint32_t i = 1; i <= rounds; ++i) {
    announced.v.store(0);
    const uint32_t old = word.v.load();
    start.v.store(i, std::memory_order_release);
    Delay(i * 5 % 31);
    announced.v.store(1, std::memory_order_relaxed);
    std::atomic_thread_fence(std::memory_order_seq_cst);
    const Reservation r = Lwarx(granule.v, word.v);
    const bool first = Stwcx(scheme, granule.v, word.v, r, r.value) && r.value == old;
    while (done.v.load(std::memory_order_acquire) != i) {
    }
    missed += first && result == kMissed;
  }
  waker.join();
  return missed;
}

int main(int argc, char** argv) {
  const uint32_t rounds = argc > 1 ? uint32_t(std::strtoul(argv[1], nullptr, 10)) : 5000000;
  const uint32_t control = CountMissed(SameValue::kCheck, rounds);
  const uint32_t shipped = CountMissed(SameValue::kPublish, rounds);
  std::printf("%u rounds: check-only missed %u, shipped scheme missed %u\n", rounds, control, shipped);
  if (!control) std::puts("INCONCLUSIVE: the unsound control shows no miss; use more rounds or other cores");
  return shipped ? 1 : control ? 0 : 2;
}
