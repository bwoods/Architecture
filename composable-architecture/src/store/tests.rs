use crate::Reducer;
use crate::effects::Effects;
use crate::testing::TestStore;

#[test]
fn future_effect_sends_its_action_when_it_resolves() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Action {
        Start,
        Done,
    }

    use Action::{Done, Start as Begin};

    #[derive(Clone, Debug, Default, PartialEq)]
    struct Later {
        done: bool,
    }

    impl Reducer for Later {
        type Action = Action;

        fn reduce(&mut self, action: Self::Action, send: impl Effects<Action = Self::Action>) {
            match action {
                Begin => {
                    send.future(async { Some(Done) });
                }
                Done => self.done = true,
            }
        }
    }

    let store = TestStore::with_initial(Later::default());
    store.send(Begin, |_| {});
    store.recv(Done, |state| state.done = true);

    assert!(store.into_inner().done);
}

#[test]
fn task_dropped_before_its_first_poll_sends_nothing() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Action {
        Start,
        Tick,
    }

    #[derive(Clone, Debug, PartialEq)]
    struct Cancelled;

    impl Reducer for Cancelled {
        type Action = Action;

        fn reduce(&mut self, action: Self::Action, send: impl Effects<Action = Self::Action>) {
            match action {
                Action::Start => {
                    // dropping cancels before the first poll
                    drop(send.task(futures::stream::iter([Action::Tick])));
                }
                Action::Tick => unreachable!(),
            }
        }
    }

    let store = TestStore::with_initial(Cancelled);
    store.send(Action::Start, |_| {});

    assert_eq!(store.into_inner(), Cancelled);
}

#[test]
fn sender_action_from_another_thread() {
    use crate::Store;
    use std::sync::mpsc::{Sender as Mailbox, channel};
    use std::time::Duration;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Action {
        Start,
        Ping,
    }

    struct State {
        pings: usize,
        ack: Option<Mailbox<()>>,
    }

    impl Reducer for State {
        type Action = Action;

        fn reduce(&mut self, action: Action, send: impl Effects<Action = Action>) {
            match action {
                Action::Start => {
                    let sender = send.clone().sender();

                    fn assert_send_sync<T: Send + Sync>(_: &T) {}
                    assert_send_sync(&sender); // compile-time assertion

                    std::thread::spawn(move || {
                        let _ = sender(Action::Ping);
                    });
                }
                Action::Ping => {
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

    store.send(Action::Start);
    received
        .recv_timeout(Duration::from_secs(10))
        .expect("the ping never arrived");

    assert_eq!(store.into_inner().pings, 1);
}

#[test]
fn sender_outliving_its_store_reports_failure() {
    use crate::Store;
    use std::sync::mpsc::{Sender as Mailbox, channel};
    use std::time::Duration;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Action {
        Give,
        Ping,
    }

    #[allow(clippy::type_complexity)]
    struct State {
        out: Mailbox<Box<dyn Fn(Action) -> Result<(), ()> + Send + Sync>>,
    }

    impl Reducer for State {
        type Action = Action;

        fn reduce(&mut self, action: Action, send: impl Effects<Action = Action>) {
            match action {
                Action::Give => {
                    let _ = self.out.send(Box::new(send.clone().sender()));
                }
                Action::Ping => {}
            }
        }
    }

    let (out, received) = channel();
    let store: Store<State> = Store::new(move || State { out });

    store.send(Action::Give);
    let sender = received
        .recv_timeout(Duration::from_secs(10))
        .expect("no sender");

    // stops the reactor and joins it, so the queue behind the sender is gone
    store.into_inner();

    assert!(sender(Action::Ping).is_err());
}

#[test]
fn scoped_sender_converts_child_actions() {
    use crate::Store;
    use std::sync::mpsc::{Sender as Mailbox, channel};
    use std::time::Duration;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Child {
        Ping,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Action {
        Start,
        Child(Child),
    }

    impl From<Child> for Action {
        fn from(child: Child) -> Self {
            Action::Child(child)
        }
    }

    struct State {
        pings: usize,
        ack: Mailbox<()>,
    }

    impl Reducer for State {
        type Action = Action;

        fn reduce(&mut self, action: Action, send: impl Effects<Action = Action>) {
            match action {
                // scoped down, so this arm never names the child's parent
                Action::Start => {
                    let sender = send.scope::<Child>().sender();

                    std::thread::spawn(move || {
                        let _ = sender(Child::Ping);
                    });
                }
                Action::Child(Child::Ping) => {
                    self.pings += 1;
                    let _ = self.ack.send(());
                }
            }
        }
    }

    let (ack, received) = channel();
    let store: Store<State> = Store::new(move || State {
        pings: 0,
        ack: ack.clone(),
    });

    store.send(Action::Start);
    received
        .recv_timeout(Duration::from_secs(10))
        .expect("the ping never arrived");

    assert_eq!(store.into_inner().pings, 1);
}

#[test]
fn store_send_and_sender_reach_the_same_reducer() {
    use crate::Store;
    use std::sync::mpsc::{Sender as Mailbox, channel};
    use std::time::Duration;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Action {
        Start,
        Ping,
    }

    struct State {
        pings: usize,
        ack: Mailbox<()>,
    }

    impl Reducer for State {
        type Action = Action;

        fn reduce(&mut self, action: Action, send: impl Effects<Action = Action>) {
            match action {
                Action::Start => {
                    let sender = send.clone().sender();

                    std::thread::spawn(move || {
                        let _ = sender(Action::Ping);
                    });
                }
                Action::Ping => {
                    self.pings += 1;
                    let _ = self.ack.send(());
                }
            }
        }
    }

    let (ack, received) = channel();
    let store: Store<State> = Store::new(move || State {
        pings: 0,
        ack: ack.clone(),
    });

    // one from the application, one from the worker
    store.send(Action::Ping);
    store.send(Action::Start);

    received
        .recv_timeout(Duration::from_secs(10))
        .expect("the first ping never arrived");
    received
        .recv_timeout(Duration::from_secs(10))
        .expect("the second ping never arrived");

    assert_eq!(store.into_inner().pings, 2);
}
