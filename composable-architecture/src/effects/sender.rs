use crate::effects::Inner;
use std::cell::RefCell;
use std::rc::Weak;
use std::sync::Arc;

/// Something that can send actions back into its [`Store`][crate::Store].
pub trait Sender: Clone + 'static {
    type Event: Send;

    fn sender(self) -> impl Fn(Self::Event) -> Result<(), ()> + Send;
}

impl<Action: 'static + Send> Sender for Weak<RefCell<Inner<Action>>> {
    type Event = Action;

    #[inline]
    fn sender(self) -> impl Fn(Self::Event) -> Result<(), ()> + Send {
        let queue = self
            .upgrade()
            .map(|effects| Arc::downgrade(&effects.borrow().remote));

        move |event: Action| match &queue {
            Some(queue) => match queue.upgrade() {
                Some(queue) => {
                    queue.send(event);
                    Ok(())
                }
                None => Err(()),
            },
            None => Err(()),
        }
    }
}
