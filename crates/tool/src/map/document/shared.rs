//! A node's content, held once by every tree it stands in unchanged. An
//! edit of a large map copies the nodes it changes and no other.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::cell::OnceCell;
use std::fmt;
use std::ops::Deref;
use std::rc::Rc;

/// Content `T`, with what reading worked out of it (`R`: a brush's solid,
/// say). [`Shared::edit`] is the one way to change the content, and it drops
/// the reading, so a reading is never of other content.
pub(crate) struct Shared<T, R>(Rc<Held<T, R>>);

struct Held<T, R> {
    content: T,
    reading: OnceCell<R>,
    /// The parser made this content from its text and nothing changed it.
    parsed: bool,
}

impl<T, R> Shared<T, R> {
    /// Content no text was read for.
    pub(crate) fn new(content: T) -> Self {
        Self::held(content, false)
    }

    /// Content as the parser read it.
    pub(super) fn parsed(content: T) -> Self {
        Self::held(content, true)
    }

    fn held(content: T, parsed: bool) -> Self {
        Self(Rc::new(Held {
            content,
            reading: OnceCell::new(),
            parsed,
        }))
    }

    /// Whether the content is what the parser read from its own text.
    pub(super) fn is_parsed(&self) -> bool {
        self.0.parsed
    }

    /// Whether both trees hold the one content, so nothing in it differs.
    pub(super) fn is(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// The reading of the content, worked out on first use.
    pub(crate) fn reading(&self, read: impl FnOnce(&T) -> R) -> &R {
        self.0.reading.get_or_init(|| read(&self.0.content))
    }
}

impl<T: Clone, R> Shared<T, R> {
    /// The content, to change: this tree's own from now on.
    pub(crate) fn edit(&mut self) -> &mut T {
        if Rc::get_mut(&mut self.0).is_none() {
            *self = Self::new(self.0.content.clone());
        }
        let held = Rc::get_mut(&mut self.0).expect("this tree alone holds it");
        held.reading = OnceCell::new();
        held.parsed = false;
        &mut held.content
    }
}

impl<T, R> Clone for Shared<T, R> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<T, R> Deref for Shared<T, R> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0.content
    }
}

impl<T: fmt::Debug, R> fmt::Debug for Shared<T, R> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.content.fmt(formatter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edit_changes_one_holder_and_drops_the_reading() {
        let first: Shared<String, usize> = Shared::parsed("four".to_string());
        assert_eq!(*first.reading(|text| text.len()), 4);
        let mut second = first.clone();
        second.edit().push_str("teen");
        assert_eq!((first.as_str(), second.as_str()), ("four", "fourteen"));
        assert_eq!(*first.reading(|_| unreachable!("kept")), 4);
        assert_eq!(*second.reading(|text| text.len()), 8);
        assert!(first.is_parsed() && !second.is_parsed());
        // One that no other tree holds drops its reading too.
        second.edit().clear();
        assert_eq!(*second.reading(|text| text.len()), 0);
    }
}
