//! What SCIP does not say, read from the source with syn: where function bodies, signatures and pointers are and
//! what `extern` blocks declare.

use anyhow::Result;
use proc_macro2::{LineColumn, Span, extra::DelimSpan};
use syn::{
    spanned::Spanned,
    visit::{self, Visit},
};

use super::scip::{Occurrence, Outermost, Place, Range};

/// Marks what function bodies, signatures and pointers name and what `extern` blocks declare. rust-analyzer may index
/// two declarations of the same C function as one item at the crate's root, which would look like a call up to it.
pub(crate) fn mark(occurrences: &mut [Occurrence], source: &str) -> Result<()> {
    let mut blocks = Blocks {
        lines: source.lines().collect(),
        bodies: Vec::new(),
        signatures: Vec::new(),
        pointers: Vec::new(),
        fields: Vec::new(),
        foreign: Vec::new(),
    };
    blocks.visit_file(&syn::parse_file(source)?);
    let outermost = |ranges: Vec<Range>| Outermost::new(ranges.into_iter().map(|r| (r, ())).collect());
    let (bodies, signatures) = (outermost(blocks.bodies), outermost(blocks.signatures));
    let (pointers, fields, foreign) = (outermost(blocks.pointers), outermost(blocks.fields), outermost(blocks.foreign));
    for o in occurrences {
        let within = |ranges: &Outermost<()>| ranges.around(o.range).is_some();
        o.place = if within(&bodies) {
            Place::Body
        } else if within(&signatures) {
            Place::Signature
        } else if within(&pointers) {
            Place::Pointer
        } else if within(&fields) {
            Place::Field
        } else {
            Place::Outside
        };
        o.foreign = o.definition && within(&foreign);
    }
    Ok(())
}

/// The braces of function bodies and of `extern` blocks, function signatures, what pointers point to, and the types
/// of fields.
struct Blocks<'s> {
    lines: Vec<&'s str>,
    bodies: Vec<Range>,
    signatures: Vec<Range>,
    pointers: Vec<Range>,
    fields: Vec<Range>,
    foreign: Vec<Range>,
}

impl Blocks<'_> {
    /// From the opening brace to the closing one.
    fn braces(&self, braces: &DelimSpan) -> Range {
        self.range(braces.open().start(), braces.close().end())
    }

    fn spanned(&self, node: &impl Spanned) -> Range {
        let span: Span = node.span();
        self.range(span.start(), span.end())
    }

    /// As SCIP counts: lines from zero, columns in bytes.
    fn range(&self, from: LineColumn, to: LineColumn) -> Range {
        let at = |p: LineColumn| {
            let text = self.lines.get(p.line - 1).copied().unwrap_or_default();
            let column = text.char_indices().nth(p.column).map_or(text.len(), |(byte, _)| byte);
            [p.line as u64 - 1, column as u64]
        };
        let ([line, column], [end_line, end]) = (at(from), at(to));
        [line, column, end_line, end]
    }
}

impl<'ast> Visit<'ast> for Blocks<'_> {
    fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
        self.signatures.push(self.spanned(&f.sig));
        self.bodies.push(self.braces(&f.block.brace_token.span));
        visit::visit_item_fn(self, f);
    }

    fn visit_impl_item_fn(&mut self, f: &'ast syn::ImplItemFn) {
        self.signatures.push(self.spanned(&f.sig));
        self.bodies.push(self.braces(&f.block.brace_token.span));
        visit::visit_impl_item_fn(self, f);
    }

    fn visit_trait_item_fn(&mut self, f: &'ast syn::TraitItemFn) {
        self.signatures.push(self.spanned(&f.sig));
        if let Some(body) = &f.default {
            self.bodies.push(self.braces(&body.brace_token.span));
        }
        visit::visit_trait_item_fn(self, f);
    }

    fn visit_field(&mut self, field: &'ast syn::Field) {
        self.fields.push(self.spanned(&field.ty));
        visit::visit_field(self, field);
    }

    fn visit_type_reference(&mut self, reference: &'ast syn::TypeReference) {
        self.pointers.push(self.spanned(&reference.elem));
        visit::visit_type_reference(self, reference);
    }

    fn visit_type_ptr(&mut self, pointer: &'ast syn::TypePtr) {
        self.pointers.push(self.spanned(&pointer.elem));
        visit::visit_type_ptr(self, pointer);
    }

    fn visit_type_path(&mut self, path: &'ast syn::TypePath) {
        if let Some(last) = path.path.segments.last()
            && last.ident == "Weak"
        {
            self.pointers.push(self.spanned(&last.arguments));
        }
        visit::visit_type_path(self, path);
    }

    /// A macro's call that holds items, such as `object! { struct Tree { .. } }`, keeps the spans of its tokens, so its
    /// items mark the source as if they stood outside it.
    fn visit_macro(&mut self, call: &'ast syn::Macro) {
        if let Ok(file) = syn::parse2::<syn::File>(call.tokens.clone()) {
            self.visit_file(&file);
        }
        visit::visit_macro(self, call);
    }

    fn visit_item_foreign_mod(&mut self, block: &'ast syn::ItemForeignMod) {
        self.foreign.push(self.braces(&block.brace_token.span));
        visit::visit_item_foreign_mod(self, block);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::symbol::Symbol;

    /// The occurrence of `word` on `line` of `source`.
    fn at(source: &str, line: usize, word: &str, definition: bool) -> Occurrence {
        let column = source.lines().nth(line).unwrap().find(word).unwrap();
        let (line, column) = (line as u64, column as u64);
        let range = [line, column, line, column + word.len() as u64];
        let symbol = Symbol::parse("item().").unwrap();
        Occurrence { range, symbol, definition, enclosing: None, place: Place::Outside, foreign: false }
    }

    #[test]
    fn a_body_is_inside_the_braces_after_the_signature() {
        let source = "fn first<const N: usize>(bytes: [u8; { N }]) -> impl Fn() -> Order {\n    Order::new\n}";
        let mut occurrences =
            vec![at(source, 0, "first", true), at(source, 0, "Order", false), at(source, 1, "Order", false)];
        mark(&mut occurrences, source).unwrap();
        let places: Vec<Place> = occurrences.iter().map(|o| o.place).collect();
        assert_eq!(places, [Place::Signature, Place::Signature, Place::Body]);
    }

    #[test]
    fn a_signature_ends_where_the_body_starts() {
        let source = "fn total(cart: Cart) -> Price {\n    Price::ZERO\n}";
        let mut occurrences =
            vec![at(source, 0, "Cart", false), at(source, 0, "Price", false), at(source, 1, "Price::ZERO", false)];
        mark(&mut occurrences, source).unwrap();
        let places: Vec<Place> = occurrences.iter().map(|o| o.place).collect();
        assert_eq!(places, [Place::Signature, Place::Signature, Place::Body]);
    }

    #[test]
    fn a_field_behind_a_pointer_owns_nothing() {
        let source = "struct Line<'c> {\n    cart: &'c Cart,\n    order: Weak<Order>,\n    price: Rc<Price>,\n}";
        let mut occurrences =
            vec![at(source, 1, "Cart", false), at(source, 2, "Order", false), at(source, 3, "Price", false)];
        mark(&mut occurrences, source).unwrap();
        let places: Vec<Place> = occurrences.iter().map(|o| o.place).collect();
        assert_eq!(places, [Place::Pointer, Place::Pointer, Place::Field]);
    }

    #[test]
    fn a_bound_is_no_field() {
        let source = "trait Discount: AsRef<Coupon> {}\nstruct Coupon {\n    rule: Box<dyn Discount>,\n}";
        let mut occurrences = vec![at(source, 0, "Coupon", false), at(source, 2, "Discount", false)];
        mark(&mut occurrences, source).unwrap();
        let places: Vec<Place> = occurrences.iter().map(|o| o.place).collect();
        assert_eq!(places, [Place::Outside, Place::Field]);
    }

    #[test]
    fn a_field_in_a_macro_call_is_a_field() {
        let source = "items! {\n    struct Shelf {\n        bins: Vec<Bin>,\n    }\n}";
        let mut occurrences = vec![at(source, 2, "Bin", false)];
        mark(&mut occurrences, source).unwrap();
        assert_eq!(occurrences[0].place, Place::Field);
    }

    #[test]
    fn a_declaration_has_no_body() {
        let source = "trait Cart {\n    fn total(&self) -> Price;\n}\nfn tax() -> Price { Price::ZERO }";
        let mut occurrences = vec![at(source, 1, "Price", false), at(source, 3, "Price::ZERO", false)];
        mark(&mut occurrences, source).unwrap();
        let places: Vec<Place> = occurrences.iter().map(|o| o.place).collect();
        assert_eq!(places, [Place::Signature, Place::Body]);
    }

    #[test]
    fn braces_in_literals_do_not_open_an_extern_block() {
        let source = "unsafe extern \"C\" {\n    // }\n    fn checkout();\n}\nconst OPEN: char = '{';\nfn refund() {}";
        let mut occurrences = vec![at(source, 2, "checkout", true), at(source, 5, "refund", true)];
        mark(&mut occurrences, source).unwrap();
        let foreign: Vec<bool> = occurrences.iter().map(|o| o.foreign).collect();
        assert_eq!(foreign, [true, false]);
    }
}
