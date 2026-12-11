pub(crate) mod refund;

/// An order moves through its states as types: each step returns the next one.
pub(crate) struct Order;

pub(crate) struct DraftOrder;

pub(crate) struct PlacedOrder;

impl Order {
    pub(crate) fn draft() -> DraftOrder {
        DraftOrder
    }
}

impl DraftOrder {
    pub(crate) fn place(self) -> PlacedOrder {
        PlacedOrder
    }
}

impl PlacedOrder {
    pub(crate) fn pay(self) -> Order {
        Order
    }
}

pub(crate) fn number() -> u32 {
    1
}
