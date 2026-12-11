pub(crate) fn fee() -> u32 {
    crate::money::round(1)
}

/// A price rule and the quote it gives, which keeps its rule.
pub(crate) trait Pricing {
    fn quote(&self) -> Quote;
}

pub(crate) struct Quote {
    pub(crate) rule: Box<dyn Pricing>,
}
