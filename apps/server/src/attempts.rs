//! Passwords tried one after another are slowed down.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Mistakes that cost nothing
const FREE: u32 = 5;
const LONGEST: Duration = Duration::from_secs(60);
/// After which mistakes are forgotten
const FORGOTTEN: Duration = Duration::from_secs(3600);
/// Passwords checked at once: each takes some 20 MB
const AT_ONCE: usize = 4;

/// The mistakes made for each name, there or not: it isn't told which are
#[derive(Default)]
pub struct Attempts(Mutex<State>);

#[derive(Default)]
struct State {
    mistakes: HashMap<String, (u32, Instant)>,
    checking: usize,
}

impl Attempts {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Checks the password of a name, or tells how many seconds to wait before
    pub fn check<T>(
        &self,
        name: &str,
        check: impl FnOnce() -> Option<T>,
    ) -> Result<Option<T>, u64> {
        let name: String = name.trim().to_lowercase().chars().take(64).collect();
        {
            let mut state = self.state();
            let now = Instant::now();
            state
                .mistakes
                .retain(|_, (_, last)| now.duration_since(*last) < FORGOTTEN);
            if let Some((count, last)) = state.mistakes.get(&name) {
                let left = delay(*count).saturating_sub(now.duration_since(*last));
                if !left.is_zero() {
                    return Err(left.as_secs() + 1);
                }
            }
            if state.checking >= AT_ONCE {
                return Err(1);
            }
            state.checking += 1;
            // Counted before it is known: many at once would all be free
            let (count, last) = state.mistakes.entry(name.clone()).or_insert((0, now));
            *count += 1;
            *last = now;
        }
        let done = check();
        let mut state = self.state();
        state.checking -= 1;
        if done.is_some() {
            state.mistakes.remove(&name);
        }
        Ok(done)
    }
}

/// How long to wait after so many mistakes
fn delay(count: u32) -> Duration {
    match count.checked_sub(FREE) {
        None => Duration::ZERO,
        Some(more) => Duration::from_secs(1 << more.min(6)).min(LONGEST),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mistakes_slow_down_their_name_alone() {
        let attempts = Attempts::default();
        for _ in 0..FREE {
            assert_eq!(attempts.check("Anna", || None::<()>), Ok(None));
        }
        assert!(attempts.check(" anna", || Some(())).is_err());
        assert_eq!(attempts.check("ben", || Some(())), Ok(Some(())));
        assert_eq!(delay(FREE + 3), Duration::from_secs(8));
        assert_eq!(delay(u32::MAX), LONGEST);
    }

    #[test]
    fn a_password_found_forgets_the_mistakes() {
        let attempts = Attempts::default();
        for _ in 0..3 {
            for _ in 0..FREE - 1 {
                assert_eq!(attempts.check("anna", || None::<()>), Ok(None));
            }
            assert_eq!(attempts.check("anna", || Some(())), Ok(Some(())));
        }
    }
}
