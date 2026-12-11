pub(crate) mod line;

/// A cart and its lines, which point back to it: no recursive type.
pub(crate) struct Cart<'c> {
    pub(crate) lines: Vec<Line<'c>>,
}

pub(crate) struct Line<'c> {
    pub(crate) cart: &'c Cart<'c>,
}
