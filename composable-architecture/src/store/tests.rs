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

//
// The reducer builds a `Handle` on the reactor thread and moves it to another one. The
// handle is `Send` by construction, so nothing has to be proved at the `spawn`.
//

#[test]
fn a_sender_pumps_an_action_from_another_thread() {
    use crate::Store;
    use std::sync::mpsc::{Sender as Mailbox, channel};
    use std::time::Duration;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Remote {
        Start,
        Ping,
    }

    struct State {
        pings: usize,
        ack: Option<Mailbox<()>>,
    }

    impl Reducer for State {
        type Action = Remote;

        fn reduce(&mut self, action: Remote, send: impl Effects<Action = Remote>) {
            match action {
                Remote::Start => {
                    let handle = send.sender().expect("no sender");
                    std::thread::spawn(move || {
                        let _ = handle.send(Remote::Ping);
                    });
                }
                Remote::Ping => {
                    self.pings += 1;
                    if let Some(ack) = self.ack.take() {
                        let _ = ack.send(());
                    }
                }
            }
        }
    }

    let (ack, received) = channel();
    let store: Store<State> = Store::new(move || State {
        pings: 0,
        ack: Some(ack),
    });

    store.send(Remote::Start);
    received
        .recv_timeout(Duration::from_secs(10))
        .expect("the ping never arrived");

    assert_eq!(store.into_inner().pings, 1);
}

#[test]
fn a_handle_outliving_its_store_reports_failure() {
    use crate::{Handle, Store};
    use std::sync::mpsc::{Sender as Mailbox, channel};
    use std::time::Duration;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Remote {
        Give,
        Ping,
    }

    struct State {
        out: Mailbox<Handle<Remote>>,
    }

    impl Reducer for State {
        type Action = Remote;

        fn reduce(&mut self, action: Remote, send: impl Effects<Action = Remote>) {
            match action {
                Remote::Give => {
                    let _ = self.out.send(send.sender().expect("no sender"));
                }
                Remote::Ping => {}
            }
        }
    }

    let (out, received) = channel();
    let store: Store<State> = Store::new(move || State { out });

    store.send(Remote::Give);
    let handle = received
        .recv_timeout(Duration::from_secs(10))
        .expect("no handle");

    // stops the reactor and joins it, so the queue behind the handle is gone
    store.into_inner();

    assert!(!handle.send(Remote::Ping));
}

#[test]
fn a_parent_can_scope_a_handle_for_a_child() {
    use crate::Store;
    use std::sync::mpsc::{Sender as Mailbox, channel};
    use std::time::Duration;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Child {
        Ping,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Parent {
        Start,
        Child(Child),
    }

    impl From<Child> for Parent {
        fn from(child: Child) -> Self {
            Parent::Child(child)
        }
    }

    struct State {
        ack: Option<Mailbox<()>>,
    }

    impl Reducer for State {
        type Action = Parent;

        fn reduce(&mut self, action: Parent, send: impl Effects<Action = Parent>) {
            match action {
                // the child never names `Parent`; the handle converts on the way in
                Parent::Start => {
                    let handle = send.sender().expect("no sender").scope::<Child>();
                    let _ = handle.send(Child::Ping);
                }
                Parent::Child(Child::Ping) => {
                    if let Some(ack) = self.ack.take() {
                        let _ = ack.send(());
                    }
                }
            }
        }
    }

    let (ack, received) = channel();
    let store: Store<State> = Store::new(move || State { ack: Some(ack) });

    store.send(Parent::Start);
    received
        .recv_timeout(Duration::from_secs(10))
        .expect("the ping never arrived");
}