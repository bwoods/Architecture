use crate::Reducer;
use crate::effects::Effects;
use crate::testing::TestStore;

#[derive(Clone, Copy, Debug, PartialEq)]
enum LaterAction {
    Start,
    Done,
}

use LaterAction::{Done, Start as Begin};

#[derive(Clone, Debug, Default, PartialEq)]
struct Later {
    done: bool,
}

impl Reducer for Later {
    type Action = LaterAction;

    fn reduce(&mut self, action: Self::Action, send: impl Effects<Action = Self::Action>) {
        match action {
            Begin => {
                send.future(async { Some(Done) });
            }
            Done => self.done = true,
        }
    }
}

#[test]
fn a_future_effect_sends_its_action_when_it_resolves() {
    let store = TestStore::with_initial(Later::default());
    store.send(Begin, |_| {});
    store.recv(Done, |state| state.done = true);

    assert!(store.into_inner().done);
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum CancelledAction {
    Start,
    Tick,
}

#[derive(Clone, Debug, PartialEq)]
struct Cancelled;

impl Reducer for Cancelled {
    type Action = CancelledAction;

    fn reduce(&mut self, action: Self::Action, send: impl Effects<Action = Self::Action>) {
        match action {
            CancelledAction::Start => {
                // dropping cancels before the first poll
                drop(send.task(futures::stream::iter([CancelledAction::Tick])));
            }
            CancelledAction::Tick => unreachable!(),
        }
    }
}

#[test]
fn a_task_dropped_before_its_first_poll_sends_nothing() {
    let store = TestStore::with_initial(Cancelled);
    store.send(CancelledAction::Start, |_| {});

    assert_eq!(store.into_inner(), Cancelled);
}
