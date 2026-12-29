use super::*;
use futures::stream::abortable;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    Tick,
}

#[allow(clippy::type_complexity)]
struct SchedulerEvents {
    now: Instant,
    scheduled: RefCell<
        Vec<(
            Option<Instant>,
            Pin<Box<dyn Stream<Item = ControlFlow<Instant, Action>>>>,
        )>,
    >,
}

impl SchedulerEvents {
    fn new(now: Instant) -> Self {
        Self {
            now,
            scheduled: RefCell::new(Vec::new()),
        }
    }

    fn count(&self) -> usize {
        self.scheduled.borrow().len()
    }

    /// Polls the most recently scheduled stream up to `n` times
    fn poll_last_n(&self, n: usize) -> Vec<ControlFlow<Instant, Action>> {
        let mut scheduled = self.scheduled.borrow_mut();
        let (_, stream) = scheduled.last_mut().expect("nothing was scheduled");

        let waker = futures::task::noop_waker();
        let mut context = Context::from_waker(&waker);

        let mut items = Vec::new();
        for _ in 0..n {
            match stream.as_mut().poll_next(&mut context) {
                Poll::Ready(Some(item)) => items.push(item),
                Poll::Ready(None) | Poll::Pending => break,
            }
        }

        items
    }
}

impl Scheduler for SchedulerEvents {
    type Item = Action;

    fn now(&self) -> Instant {
        self.now
    }

    fn schedule_stream<S>(&self, stream: S)
    where
        S: Stream<Item = ControlFlow<Instant, Action>> + 'static,
    {
        self.scheduled.borrow_mut().push((None, Box::pin(stream)));
    }

    fn schedule_task<S>(&self, stream: S, when: Option<Instant>) -> Task
    where
        S: Stream<Item = ControlFlow<Instant, Action>> + 'static,
    {
        let (stream, handle) = abortable(stream);
        self.schedule_stream(stream);

        Task {
            handle: Some(handle),
            when,
        }
    }
}

#[test]
fn at_yields_the_instant_then_the_action() {
    let start = Instant::now();
    let collector = SchedulerEvents::new(start);
    let when = start + Duration::from_secs(5);
    let _task = collector.at(when, Action::Tick);

    assert_eq!(collector.count(), 1);
    assert_eq!(
        collector.poll_last_n(4),
        [
            ControlFlow::Break(when),
            ControlFlow::Continue(Action::Tick),
        ]
    );
}

#[test]
fn a_task_is_cancelled_when_dropped_before_its_first_poll() {
    let start = Instant::now();
    let collector = SchedulerEvents::new(start);
    collector.at(start + Duration::from_secs(5), Action::Tick);

    assert_eq!(collector.count(), 1);
    assert_eq!(collector.poll_last_n(4), []);
}

#[test]
fn every_leading_sends_first_then_arms_the_next() {
    let start = Instant::now();
    let collector = SchedulerEvents::new(start);
    let duration = Duration::from_secs(1);
    let _task = collector.every(Interval::Leading(duration), Action::Tick);

    assert_eq!(
        collector.poll_last_n(4),
        [
            ControlFlow::Continue(Action::Tick),
            ControlFlow::Break(start + duration),
            ControlFlow::Continue(Action::Tick),
            ControlFlow::Break(start + duration * 2),
        ]
    );
}

#[test]
fn every_trailing_waits_one_duration_before_the_first_action() {
    let start = Instant::now();
    let collector = SchedulerEvents::new(start);
    let duration = Duration::from_secs(1);
    let _task = collector.every(Interval::Trailing(duration), Action::Tick);

    assert_eq!(
        collector.poll_last_n(3),
        [
            ControlFlow::Break(start + duration),
            ControlFlow::Continue(Action::Tick),
            ControlFlow::Break(start + duration * 2),
        ]
    );
}

#[test]
fn every_ends_when_the_interval_overflows() {
    let start = Instant::now();
    let collector = SchedulerEvents::new(start);
    let _task = collector.every(Interval::Trailing(Duration::MAX), Action::Tick);

    // duration × n overflows, so there is no next instant
    assert_eq!(collector.poll_last_n(4), []);
}

#[test]
fn every_leading_sends_once_then_ends_when_the_interval_overflows() {
    let start = Instant::now();
    let collector = SchedulerEvents::new(start);
    let _task = collector.every(Interval::Leading(Duration::MAX), Action::Tick);

    assert_eq!(
        collector.poll_last_n(4),
        [ControlFlow::Continue(Action::Tick)]
    );
}

#[test]
fn after_on_overflow_never_fires() {
    let start = Instant::now();
    let collector = SchedulerEvents::new(start);
    let _task = collector.after(Duration::MAX, Action::Tick);

    assert_eq!(collector.count(), 1);
    assert_eq!(collector.poll_last_n(1), []); // pending forever; unlike `every`
}

#[test]
fn leading_debounce_drops_actions_inside_the_interval() {
    let start = Instant::now();
    let mut collector = SchedulerEvents::new(start);
    let duration = Duration::from_secs(1);
    let mut previous = None;

    collector.debounce(Action::Tick, &mut previous, Interval::Leading(duration));
    assert_eq!(previous.as_ref().unwrap().when, Some(start));

    // inside the interval: dropped, and `previous` is left alone
    collector.debounce(Action::Tick, &mut previous, Interval::Leading(duration));
    assert_eq!(collector.count(), 1);
    assert_eq!(previous.as_ref().unwrap().when, Some(start));

    // outside the interval: sent
    collector.now = start + duration;
    collector.debounce(Action::Tick, &mut previous, Interval::Leading(duration));
    assert_eq!(collector.count(), 2);
    assert_eq!(previous.as_ref().unwrap().when, Some(start + duration));
}

#[test]
fn throttle_reschedules_around_an_unsent_action() {
    let start = Instant::now();
    let mut collector = SchedulerEvents::new(start);
    let duration = Duration::from_secs(1);
    let mut previous = None;

    // no previous: Trailing waits a full duration
    collector.throttle(Action::Tick, &mut previous, Interval::Trailing(duration));
    assert_eq!(previous.as_ref().unwrap().when, Some(start + duration));
    assert_eq!(collector.count(), 1);

    // previous has not fired yet: replace it, keeping its instant
    collector.now = start + duration / 2;
    collector.throttle(Action::Tick, &mut previous, Interval::Trailing(duration));
    assert_eq!(previous.as_ref().unwrap().when, Some(start + duration));
    assert_eq!(collector.count(), 2);

    // previous fired within the interval: push it out by one duration
    collector.now = start + duration + duration / 2;
    collector.throttle(Action::Tick, &mut previous, Interval::Trailing(duration));
    assert_eq!(previous.as_ref().unwrap().when, Some(start + duration * 2));
    assert_eq!(collector.count(), 3);
}
