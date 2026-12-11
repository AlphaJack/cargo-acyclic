pub(crate) fn total() -> u32 {
    shop::open();
    crate::receipt::lines()
}
