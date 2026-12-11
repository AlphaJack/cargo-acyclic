//! The files of a target: its root and the files its `mod` declarations load, found as rustc finds them.

use std::collections::BTreeSet;

use syn::visit::{self, Visit};

/// The files of the target whose root is `root`, each from the workspace's folder with `/`. `read` gives a file's
/// text, or none if there is no such file. A file that does not parse loads no other.
pub(crate) fn files(root: &str, mut read: impl FnMut(&str) -> Option<String>) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    // Each file with the folder of the modules it declares.
    let mut queue = vec![(root.to_owned(), parent(root).to_owned())];
    while let Some((file, dir)) = queue.pop() {
        if !found.insert(file.clone()) {
            continue;
        }
        let Some(ast) = read(&file).and_then(|text| syn::parse_file(&text).ok()) else { continue };
        let mut mods = Mods { file: parent(&file).to_owned(), dirs: vec![dir], declared: Vec::new() };
        mods.visit_file(&ast);
        for declared in mods.declared {
            let loaded = match declared {
                Declared::Path(path) => Some((path.clone(), parent(&path).to_owned())),
                Declared::Named { dir, name } => {
                    let flat = join(&dir, &format!("{name}.rs"));
                    let nested = join(&dir, &format!("{name}/mod.rs"));
                    let file = if read(&flat).is_some() { flat } else { nested };
                    Some((file, join(&dir, &name)))
                }
            };
            queue.extend(loaded);
        }
    }
    found
}

/// A `mod` declaration without a body.
enum Declared {
    /// With `#[path]`: the file, which declares its modules next to it as `mod.rs` does.
    Path(String),
    /// The module `name` in the folder `dir`.
    Named { dir: String, name: String },
}

/// The `mod` declarations of a file.
struct Mods {
    /// The file's folder.
    file: String,
    /// The folder of the modules declared at each depth of inline modules.
    dirs: Vec<String>,
    declared: Vec<Declared>,
}

impl<'ast> Visit<'ast> for Mods {
    fn visit_item_mod(&mut self, module: &'ast syn::ItemMod) {
        let dir = self.dirs.last().cloned().unwrap_or_default();
        let path = path_attribute(&module.attrs);
        let name = module.ident.to_string();
        let name = name.strip_prefix("r#").unwrap_or(&name).to_owned();
        if module.content.is_none() {
            // Outside inline modules a path is from the file's folder, inside them from theirs.
            let from = if self.dirs.len() == 1 { &self.file } else { &dir };
            self.declared.push(match path {
                Some(path) => Declared::Path(join(from, &path)),
                None => Declared::Named { dir, name },
            });
            return;
        }
        self.dirs.push(join(&dir, path.as_deref().unwrap_or(&name)));
        visit::visit_item_mod(self, module);
        self.dirs.pop();
    }
}

/// The value of `#[path = "..."]`.
fn path_attribute(attrs: &[syn::Attribute]) -> Option<String> {
    let attribute = attrs.iter().find(|a| a.path().is_ident("path"))?;
    let syn::Meta::NameValue(name_value) = &attribute.meta else { return None };
    let syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(path), .. }) = &name_value.value else { return None };
    Some(path.value())
}

/// The folder of `file`, empty at the top.
fn parent(file: &str) -> &str {
    file.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// `path` from `dir`, without `.` and with each `..` taking off a folder.
fn join(dir: &str, path: &str) -> String {
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn files_of(root: &str, tree: &[(&str, &str)]) -> Vec<String> {
        let tree: BTreeMap<&str, &str> = tree.iter().copied().collect();
        files(root, |f| tree.get(f).map(|t| (*t).to_owned())).into_iter().collect()
    }

    #[test]
    fn a_module_is_a_file_or_a_folder_with_mod_rs() {
        let tree = [
            ("src/main.rs", "mod till;\nmod receipt;\nfn main() {}"),
            ("src/till.rs", "mod drawer;"),
            ("src/till/drawer.rs", ""),
            ("src/receipt/mod.rs", "mod line;"),
            ("src/receipt/line.rs", ""),
            ("src/lib.rs", "mod cart;"),
            ("src/cart.rs", ""),
        ];
        assert_eq!(
            files_of("src/main.rs", &tree),
            ["src/main.rs", "src/receipt/line.rs", "src/receipt/mod.rs", "src/till.rs", "src/till/drawer.rs"]
        );
    }

    #[test]
    fn a_path_is_from_the_file_or_the_inline_module() {
        let tree = [
            ("src/lib.rs", "#[path = \"shared/money.rs\"]\nmod money;\nmod cart;"),
            ("src/shared/money.rs", "mod cents;"),
            ("src/shared/cents.rs", ""),
            (
                "src/cart.rs",
                "#[path = \"../tax.rs\"]\nmod tax;\nmod line {\n    #[path = \"x.rs\"]\n    mod x;\n    mod y;\n}",
            ),
            ("tax.rs", ""),
            ("src/cart/line/x.rs", ""),
            ("src/cart/line/y.rs", ""),
        ];
        assert_eq!(
            files_of("src/lib.rs", &tree),
            [
                "src/cart.rs",
                "src/cart/line/x.rs",
                "src/cart/line/y.rs",
                "src/lib.rs",
                "src/shared/cents.rs",
                "src/shared/money.rs",
                "tax.rs"
            ]
        );
    }
}
