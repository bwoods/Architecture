use crate::effects::Inner;
use std::cell::RefCell;
use std::sync::Arc;

/// A view into the [`Store`][crate::Store] that owns it, for pumping actions back in
/// from another thread.
///
/// The queue's action type is erased behind the closure, so a `Handle` is [`Send`] and
/// [`Sync`] whatever the action is. What has to be [`Send`][std::marker::Send] is the
/// *queued* action, and that is checked where the handle is built.
///
/// A handle is only a view of the store. It holds a [`Weak`][std::sync::Weak], so once
/// the `Store` has stopped, [`send`][Handle::send] hands the event back rather than
/// reporting success.
pub struct Handle<Event> {
    push: Arc<dyn Fn(Event) -> bool + Send + Sync>,
}

impl<Event> Clone for Handle<Event> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            push: self.push.clone(),
        }
    }
}

impl<Event> Handle<Event> {
    /// Sends `event` back into the store.
    ///
    /// `false` means the store is gone and the event was not delivered.
    ///
    /// The event cannot be handed back: a scoped handle has already converted it, and
    /// the reverse conversion is the partial direction.
    #[inline]
    pub fn send(&self, event: Event) -> bool {
        (self.push)(event)
    }

    /// Scopes the handle down to one that accepts child actions.
    ///
    /// The conversion happens when the event is sent, so `Child` need not be [`Send`].
    #[inline]
    pub fn scope<Child>(&self) -> Handle<Child>
    where
        Event: 'static,
        Child: 'static,
        Child: Into<Event>,
    {
        let push = self.push.clone();

        Handle {
            push: Arc::new(move |child: Child| push(child.into())),
        }
    }
}

/// Something that can produce a [`Handle`] into its [`Store`][crate::Store].
pub trait Sender: Clone + 'static {
    /// The actions this sender accepts.
    ///
    /// `Send` is not optional here. `Effects` requires this associated type, so every
    /// action in a `Store` is `Send`, and there is no separate event type standing
    /// between an action and another thread.
    type Event: Send;

    /// A [`Handle`] for pumping actions into the store from another thread.
    ///
    /// `None` if the store is gone. The handle is [`Send`] and [`Sync`] whatever the
    /// action is, so it can be moved into any thread.
    fn sender(&self) -> Option<Handle<Self::Event>>
    ;
}

impl<Action: 'static + Send> Sender for std::rc::Weak<RefCell<Inner<Action>>> {
    type Event = Action;

    #[inline]
    fn sender(&self) -> Option<Handle<Action>>
    {
        let effects = self.upgrade()?;
        // held weakly, so a handle stops working when the store does rather than
        // filling a queue nobody drains
        let queue = Arc::downgrade(&effects.borrow().remote);

        Some(Handle {
            push: Arc::new(move |event: Action| match queue.upgrade() {
                Some(queue) => {
                    queue.send(event);
                    true
                }
                None => false,
            }),
        })
    }
}