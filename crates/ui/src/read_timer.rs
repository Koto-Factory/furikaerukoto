//! The time limit of a `GetAll`, as something a future can wait for.
//!
//! zbus has a timer but keeps it to itself: it is only reachable through
//! `method_timeout`, which does not cover a call whose reply is read from the
//! message stream. So one thread per watcher waits instead. It sleeps without
//! waking up while no read is under way, and ends with its [`ReadTimer`].

use std::io;
use std::num::NonZeroU32;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

/// Bound the send and the reply, including zbus calls with flags which
/// bypass the connection's method timeout.
pub async fn within<T>(
    operation: &str,
    limit: Duration,
    future: impl Future<Output = zbus::Result<T>>,
) -> zbus::Result<T> {
    let mut timer = ReadTimer::new()?;
    timer.start(NonZeroU32::MIN, limit);
    let mut future = std::pin::pin!(future);
    std::future::poll_fn(|cx| {
        if let Poll::Ready(value) = future.as_mut().poll(cx) {
            return Poll::Ready(value);
        }
        timer.poll_expired(cx).map(|_| {
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("{operation} timed out after {} s", limit.as_secs_f64()),
            )
            .into())
        })
    })
    .await
}

/// A read by its serial, and when it has taken too long.
type Deadline = (NonZeroU32, Instant);

#[derive(Default)]
struct Shared {
    /// The read that ran out of time, until it is polled.
    expired: Option<NonZeroU32>,
    /// Who to wake then.
    waker: Option<Waker>,
}

/// At most one running deadline; see the module documentation.
pub struct ReadTimer {
    deadlines: mpsc::Sender<Option<Deadline>>,
    running: bool,
    shared: Arc<Mutex<Shared>>,
}

impl ReadTimer {
    /// Starts the thread; no deadline runs yet.
    ///
    /// # Errors
    ///
    /// If the thread cannot be started.
    pub fn new() -> io::Result<Self> {
        let (deadlines, received) = mpsc::channel();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let expiring = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("read-timer".into())
            .spawn(move || run(&received, &expiring))?;
        Ok(Self {
            deadlines,
            running: false,
            shared,
        })
    }

    /// The read with this serial expires after `timeout`. Replaces an earlier
    /// deadline.
    pub fn start(&mut self, serial: NonZeroU32, timeout: Duration) {
        self.set(Some((serial, Instant::now() + timeout)));
    }

    /// The read is over: nothing expires until the next [`Self::start`].
    pub fn stop(&mut self) {
        if self.running {
            self.set(None);
        }
    }

    fn set(&mut self, deadline: Option<Deadline>) {
        self.running = deadline.is_some();
        // The thread ends only once this sender is gone.
        let _ = self.deadlines.send(deadline);
    }

    /// The serial of a read that ran out of time. One that was replaced or
    /// stopped at the last moment may still turn up here: compare the serial.
    pub fn poll_expired(&mut self, cx: &mut Context<'_>) -> Poll<NonZeroU32> {
        let mut shared = lock(&self.shared);
        if let Some(serial) = shared.expired.take() {
            return Poll::Ready(serial);
        }
        shared.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The timer thread.
fn run(deadlines: &mpsc::Receiver<Option<Deadline>>, shared: &Mutex<Shared>) {
    let mut deadline: Option<Deadline> = None;
    loop {
        let next = match deadline {
            None => deadlines.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some((_, at)) => deadlines.recv_timeout(at.saturating_duration_since(Instant::now())),
        };
        match next {
            Ok(new) => deadline = new,
            Err(RecvTimeoutError::Timeout) => {
                let waker = {
                    let mut shared = lock(shared);
                    shared.expired = deadline.take().map(|(serial, _)| serial);
                    shared.waker.take()
                };
                if let Some(waker) = waker {
                    waker.wake();
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::poll_fn;

    use super::*;

    fn serial(n: u32) -> NonZeroU32 {
        NonZeroU32::new(n).unwrap()
    }

    fn expired(timer: &mut ReadTimer) -> NonZeroU32 {
        zbus::block_on(poll_fn(|cx| timer.poll_expired(cx)))
    }

    #[test]
    fn limits_the_whole_call_and_preserves_a_ready_reply() {
        let wait = Duration::from_millis(20);
        let value = zbus::block_on(within("Stop", wait, async { Ok(42) })).unwrap();
        assert_eq!(value, 42);
        let e = zbus::block_on(within::<()>("Stop", wait, std::future::pending())).unwrap_err();
        assert!(e.to_string().contains("Stop"));
        assert!(matches!(
            crate::launch::classify(&e),
            crate::launch::StartError::Other(_)
        ));
    }

    #[test]
    fn wakes_the_waiting_future_each_time() {
        let mut timer = ReadTimer::new().unwrap();
        for n in 1..=2 {
            let timeout = Duration::from_millis(50);
            let start = Instant::now();
            timer.start(serial(n), timeout);
            assert_eq!(expired(&mut timer), serial(n));
            assert!(start.elapsed() >= timeout);
        }
    }

    #[test]
    fn only_the_last_deadline_counts() {
        let mut timer = ReadTimer::new().unwrap();
        timer.start(serial(1), Duration::from_secs(60));
        timer.start(serial(2), Duration::from_secs(60));
        timer.stop();
        timer.start(serial(3), Duration::from_millis(10));
        assert_eq!(expired(&mut timer), serial(3));
    }

    #[test]
    fn a_stopped_deadline_does_not_expire() {
        let mut timer = ReadTimer::new().unwrap();
        timer.start(serial(1), Duration::from_millis(200));
        timer.stop();
        std::thread::sleep(Duration::from_millis(400));
        let mut cx = Context::from_waker(Waker::noop());
        assert_eq!(timer.poll_expired(&mut cx), Poll::Pending);
    }

    #[test]
    fn the_thread_ends_with_the_timer() {
        let mut timer = ReadTimer::new().unwrap();
        timer.start(serial(1), Duration::from_secs(60));
        let shared = Arc::downgrade(&timer.shared);
        drop(timer);
        let deadline = Instant::now() + Duration::from_secs(10);
        while shared.strong_count() > 0 {
            assert!(Instant::now() < deadline, "the thread still runs");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
