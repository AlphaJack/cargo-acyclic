pub(crate) fn count() -> u32 {
    crate::customers::first_order() - 1
}
