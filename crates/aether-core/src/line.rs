//! A queue between threads that takes little room in the program.
//!
//! The channel of the standard library is made for many threads at full speed and is copied for every type it carries,
//! about 3 KB each time. The desktop sends a few messages a second at most, so a lock and a list are enough. It is used
//! the same way and gives the same answers: messages arrive in order, sending fails when nobody listens anymore, and
//! listening ends when every sender is gone and the queue is empty.

use std::collections::VecDeque;
use std::sync::mpsc::{RecvError, RecvTimeoutError, SendError, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

struct State<T> {
    waiting: VecDeque<T>,
    senders: usize,
    listens: bool,
}

struct Shared<T> {
    state: Mutex<State<T>>,
    news: Condvar,
}

impl<T> Shared<T> {
    fn state(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct Sender<T>(Arc<Shared<T>>);
pub struct Receiver<T>(Arc<Shared<T>>);

pub fn channel<T>() -> (Sender<T>, Receiver<T>) {
    let state = State { waiting: VecDeque::new(), senders: 1, listens: true };
    let shared = Arc::new(Shared { state: Mutex::new(state), news: Condvar::new() });
    (Sender(shared.clone()), Receiver(shared))
}

impl<T> Sender<T> {
    /// Gives the message back when the receiver is gone.
    pub fn send(&self, message: T) -> Result<(), SendError<T>> {
        let mut s = self.0.state();
        if !s.listens {
            return Err(SendError(message));
        }
        s.waiting.push_back(message);
        drop(s);
        self.0.news.notify_one();
        Ok(())
    }
}

impl<T> Clone for Sender<T> {
    fn clone(&self) -> Self {
        self.0.state().senders += 1;
        Self(self.0.clone())
    }
}

impl<T> Drop for Sender<T> {
    fn drop(&mut self) {
        self.0.state().senders -= 1;
        self.0.news.notify_one();
    }
}

impl<T> Receiver<T> {
    /// Waits until `until` (`None` = as long as it takes).
    fn wait(&self, until: Option<Instant>) -> Result<T, RecvTimeoutError> {
        let mut s = self.0.state();
        loop {
            if let Some(m) = s.waiting.pop_front() {
                return Ok(m);
            }
            if s.senders == 0 {
                return Err(RecvTimeoutError::Disconnected);
            }
            s = match until {
                None => self.0.news.wait(s).unwrap_or_else(|e| e.into_inner()),
                Some(t) => {
                    let left = t.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return Err(RecvTimeoutError::Timeout);
                    }
                    self.0.news.wait_timeout(s, left).unwrap_or_else(|e| e.into_inner()).0
                }
            };
        }
    }

    pub fn recv(&self) -> Result<T, RecvError> {
        self.wait(None).map_err(|_| RecvError)
    }

    pub fn recv_timeout(&self, most: Duration) -> Result<T, RecvTimeoutError> {
        self.wait(Some(Instant::now() + most))
    }

    pub fn try_recv(&self) -> Result<T, TryRecvError> {
        self.wait(Some(Instant::now())).map_err(|e| match e {
            RecvTimeoutError::Timeout => TryRecvError::Empty,
            RecvTimeoutError::Disconnected => TryRecvError::Disconnected,
        })
    }
}

/// `for message in receiver`: until every sender is gone.
impl<T> Iterator for Receiver<T> {
    type Item = T;
    fn next(&mut self) -> Option<T> {
        self.recv().ok()
    }
}

impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        let mut s = self.0.state();
        s.listens = false;
        let left = std::mem::take(&mut s.waiting);
        drop(s);
        drop(left); // without the lock: a message may do something of its own when it goes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_arrive_in_order_and_the_end_is_noticed() {
        let (tx, rx) = channel();
        let other = tx.clone();
        let t = std::thread::spawn(move || (0..100).for_each(|n| tx.send(n).unwrap()));
        t.join().unwrap();
        other.send(100).unwrap();
        drop(other);
        assert_eq!(rx.collect::<Vec<_>>(), (0..=100).collect::<Vec<_>>());
    }

    #[test]
    fn waiting_and_sending_give_the_answers_of_the_standard_library() {
        let (tx, rx) = channel::<u8>();
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        assert_eq!(rx.recv_timeout(Duration::from_millis(5)), Err(RecvTimeoutError::Timeout));
        tx.send(1).unwrap();
        assert_eq!(rx.recv_timeout(Duration::ZERO), Ok(1));
        drop(rx);
        assert_eq!(tx.send(2), Err(SendError(2)));
        let (tx, rx) = channel::<u8>();
        drop(tx);
        assert_eq!(rx.recv(), Err(RecvError));
        assert_eq!(rx.try_recv(), Err(TryRecvError::Disconnected));
    }
}
