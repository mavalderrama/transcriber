//! Only one Transcriber at a time keeps a library. macOS sees to it by itself; on Windows, the second one gives way.
use std::time::{Duration, Instant};

/// Whether this one may open. The other may be opening, with no window to show yet, or closing, about to leave its place:
/// it's waited for up to `patience`. `claim` says whether the place was free, and `show` whether the other's window was.
pub fn may_open(mut claim: impl FnMut() -> bool, mut show: impl FnMut() -> bool, patience: Duration) -> bool {
    let since = Instant::now();
    loop {
        if claim() {
            return true;
        }
        if show() || since.elapsed() >= patience {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOON: Duration = Duration::from_millis(200);

    #[test]
    fn the_first_one_opens_and_looks_for_no_other() {
        assert!(may_open(|| true, || panic!("there's no other"), SOON));
    }

    #[test]
    fn the_second_shows_the_first_and_gives_way() {
        let mut shown = 0;
        let show = || {
            shown += 1;
            true
        };
        assert!(!may_open(|| false, show, SOON));
        assert_eq!(shown, 1);
    }

    #[test]
    fn one_that_is_opening_is_shown_once_it_can_be() {
        let mut looks = 0;
        let show = || {
            looks += 1;
            looks == 2
        };
        assert!(!may_open(|| false, show, Duration::from_secs(60)));
    }

    #[test]
    fn one_that_is_closing_leaves_its_place() {
        let mut tries = 0;
        let claim = || {
            tries += 1;
            tries == 2
        };
        assert!(may_open(claim, || false, Duration::from_secs(60)));
    }

    #[test]
    fn one_that_never_shows_up_isnt_waited_for_ever() {
        let start = Instant::now();
        assert!(!may_open(|| false, || false, SOON));
        assert!(start.elapsed() >= SOON && start.elapsed() < Duration::from_secs(10));
    }
}
