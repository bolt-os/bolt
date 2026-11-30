<!--
SPDX-License-Identifier: BSD-3-Clause
SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
-->

# sync

Synchronization primitives whose algorithms don't depend on where they run.

- [`Mutex<T, L>`](mutex::Mutex) is data and the lock around it, reached only through the
  [`MutexGuard`](mutex::MutexGuard) that taking the lock returns. The lock is any
  [`RawLock`](mutex::RawLock), a lock without data, so one `Mutex` serves every kind of lock.
- [`SpinLock<E>`](mutex::spin::SpinLock) is a `RawLock` whose waiters spin. It can also be used
  on its own, where there's no one value to protect.

A lock like `SpinLock` is generic over an [`Env`]: what it needs from its surroundings. In the
kernel, taking a spin lock raises the interrupt priority level; in libsystem, an environment could
block and wake with futexes; in host tests, nothing needs raising. The kernel implements `Env`
once and names its locks with type aliases, so it never spells the parameters out.

## Testing

The algorithms are tested on the host three ways, with `make test` in this directory:

| Run                                   | Checks                                                           |
|---------------------------------------|------------------------------------------------------------------|
| `cargo test`                          | the tests pass at all                                            |
| `cargo miri test`                     | undefined behavior in the `unsafe` code, data races              |
| `RUSTFLAGS="--cfg loom" cargo test`   | every interleaving of the threads: memory orderings, lost wakeups, two threads holding a lock |

[loom] can only see what goes through its own types, so locks reach atomics, the cell their data
lives in, and the hint in spin loops only through the crate's `shim` module, never through `core`
directly. That means:

- the protected data lives in `shim::UnsafeCell`, and is reached only through it: inside its
  `with_mut` closure (and `with`, in tests), or through the `MutPtr` that `get_mut` returns, which
  a guard holds for as long as the lock is. A raw pointer taken out of a closure would hide the
  access from loom. The shim has only what the crate uses: a new piece of loom's interface, like
  the `ConstPtr` a read guard would hold, is added along with what uses it;
- loom only switches threads at atomic operations, `spin_loop()` and thread operations. Dropping a
  `MutPtr` isn't one, so a pointer that outlives the store releasing a lock is only
  caught if one of those comes before it drops. A guard should drop its pointer *before* that store,
  which is also the order that's obviously right;
- every spin loop calls `shim::spin_loop()`, which under loom lets another thread run: a loop that
  doesn't would make loom explore forever;
- loom's atomics and cells can't be built in a `const fn`, so a lock's `new` is only `const`
  without `--cfg loom`;
- tests wrap their body in `shim::test::model`, which runs it once for every interleaving under
  loom, and once otherwise, and spawn threads with `shim::test::thread`.

loom tests should use two or three threads and few operations: the number of interleavings grows
very fast.

What a host test can't show — the IPL really being raised, interrupts arriving in a critical
section, the kernel's blocking — the kernel's own tests (`make test` in sys/kernel) check, with its
`Env`.

[loom]: https://github.com/tokio-rs/loom
