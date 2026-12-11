pub(crate) fn price() -> u32 {
    crate::checkout::fee()
}

/// A category holds categories and products: a recursive type.
pub(crate) struct Category {
    pub(crate) entries: Vec<Entry>,
}

pub(crate) enum Entry {
    Category(Category),
    Product(u32),
}
