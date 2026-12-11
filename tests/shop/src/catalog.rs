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

macro_rules! items {
    ($($item:item)*) => { $($item)* };
}

items! {
    /// A shelf holds bins that hold their shelves: a recursive type declared in a macro's call.
    pub(crate) struct Shelf {
        pub(crate) bins: Vec<Bin>,
    }

    pub(crate) struct Bin {
        pub(crate) shelves: Vec<Shelf>,
    }
}
