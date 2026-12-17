//! The modules and the items that use each other, and the cycles among them.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt,
};

use super::{
    scip::{Document, Occurrence, Outermost, Place, Range, contains, end, start},
    symbol::Symbol,
};

/// A place in the sources: a file from the workspace's folder and a line counted from one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Location {
    pub(crate) file: String,
    pub(crate) line: u64,
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.file, self.line)
    }
}

/// How often one node uses another, and the first place it does.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Uses {
    pub(crate) count: usize,
    pub(crate) first: Location,
}

impl fmt::Display for Uses {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let plural = if self.count == 1 { "" } else { "s" };
        write!(f, "{}, {} use{plural}", self.first, self.count)
    }
}

/// Each node's uses of others.
pub(crate) type Graph = BTreeMap<String, BTreeMap<String, Uses>>;

/// Records a use of `to` by `from` at `at`.
pub(crate) fn add(graph: &mut Graph, from: String, to: String, at: Location) {
    graph
        .entry(from)
        .or_default()
        .entry(to)
        .and_modify(|uses| {
            uses.count += 1;
            uses.first = uses.first.clone().min(at.clone());
        })
        .or_insert(Uses { count: 1, first: at });
}

/// A call from a function up to a free function of its module's ancestor.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Upcall {
    pub(crate) caller: String,
    pub(crate) callee: String,
    /// The caller's module and the ancestor.
    pub(crate) modules: (String, String),
    pub(crate) at: Location,
}

/// What a crate's sources use.
pub(crate) struct Graphs {
    /// Uses between sibling modules.
    pub(crate) modules: Graph,
    /// Uses between any two modules, each named in full: what layers check.
    pub(crate) uses: Graph,
    /// Uses in fields and signatures, but not those of a type's own inherent methods: those are code that makes or
    /// takes another type, as `DraftOrder::place` returns a `PlacedOrder`.
    pub(crate) items: Graph,
    /// The item uses that own nothing: all but those in a field's type outside a pointer. A cycle without one is a
    /// recursive type.
    pub(crate) links: BTreeSet<(String, String)>,
    pub(crate) upcalls: BTreeSet<Upcall>,
}

/// The modules and the items of the crate `name` that use each other, and the calls up to an ancestor's free function.
pub(crate) fn graphs(name: &str, documents: &[Document]) -> Graphs {
    // Each definition's item: the outermost definition around it that is not a module, and for a method
    // of an inherent `impl` block, which is no definition, its type. A trait's `impl` is an item of its
    // own, which may be in another module than its type.
    let mut owners = BTreeMap::new();
    for Document { occurrences, .. } in documents {
        let scope = Scope::new(occurrences);
        for (definition, range) in definitions(occurrences) {
            if let Some(item) = scope.outermost(range) {
                let owner = scope.self_type(item).unwrap_or(&item.symbol);
                owners.insert(&definition.symbol, owner);
            }
        }
    }
    let foreign: BTreeSet<&Symbol> = documents
        .iter()
        .flat_map(|d| &d.occurrences)
        .filter(|o| o.definition && o.foreign)
        .map(|o| &o.symbol)
        .collect();
    let module_path = |m: &[&str]| std::iter::once(name).chain(m.iter().copied()).collect::<Vec<_>>().join("::");
    let mut graphs = Graphs {
        modules: Graph::new(),
        uses: Graph::new(),
        items: Graph::new(),
        links: BTreeSet::new(),
        upcalls: BTreeSet::new(),
    };
    for Document { path, occurrences } in documents {
        // What items name, not `use` declarations: those of test modules are indexed too.
        for (used, within) in uses(occurrences) {
            let (Some(from), Some(to)) = (owners.get(&within.symbol), owners.get(&used.symbol)) else {
                continue;
            };
            if from == to {
                continue;
            }
            let at = Location { file: path.clone(), line: used.range[0] + 1 };
            // Between sibling modules below their common ancestor: a module and its ancestors may use each
            // other, as a parent re-exports its children and children use the parent's items. By where the
            // code is, which for a trait's `impl` may not be where its type is.
            let (a, b) = (within.symbol.modules(), used.symbol.modules());
            let free = used.symbol.is_free_function() && !foreign.contains(&used.symbol);
            if free && b.len() < a.len() && a.starts_with(&b) {
                graphs.upcalls.insert(Upcall {
                    caller: format!("{name}::{}", within.symbol),
                    callee: format!("{name}::{}", used.symbol),
                    modules: (module_path(&a), module_path(&b)),
                    at: at.clone(),
                });
            }
            if a != b {
                add(&mut graphs.uses, module_path(&a), module_path(&b), at.clone());
            }
            let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
            if common < a.len() && common < b.len() {
                add(&mut graphs.modules, module_path(&a[..=common]), module_path(&b[..=common]), at.clone());
            }
            if used.place != Place::Body && !within.symbol.is_inherent_method() {
                let (from, to) = (format!("{name}::{from}"), format!("{name}::{to}"));
                if used.place != Place::Field {
                    graphs.links.insert((from.clone(), to.clone()));
                }
                add(&mut graphs.items, from, to, at);
            }
        }
    }
    // Every module, so that one only its parent uses still shows in the graph.
    for definition in documents.iter().flat_map(|d| &d.occurrences).filter(|o| o.definition) {
        let path = definition.symbol.modules();
        for depth in 1..=path.len() {
            graphs.modules.entry(module_path(&path[..depth])).or_default();
        }
    }
    graphs
}

fn definitions(occurrences: &[Occurrence]) -> impl Iterator<Item = (&Occurrence, Range)> {
    occurrences.iter().filter(|o| o.definition).filter_map(|o| Some((o, o.enclosing?)))
}

/// Where the items of a document are, to find the one around a place without a scan of them all.
struct Scope<'o> {
    /// The definitions that are not modules.
    items: Outermost<&'o Occurrence>,
    /// The types named outside any item, by name, in the order they start.
    types: BTreeMap<&'o str, Vec<&'o Occurrence>>,
}

impl<'o> Scope<'o> {
    fn new(occurrences: &'o [Occurrence]) -> Self {
        let items = definitions(occurrences).filter(|(d, _)| !d.symbol.is_module()).map(|(d, r)| (r, d)).collect();
        let mut scope = Self { items: Outermost::new(items), types: BTreeMap::new() };
        for o in occurrences {
            if let Some(name) = o.symbol.type_name()
                && scope.outermost(o.range).is_none()
            {
                scope.types.entry(name).or_default().push(o);
            }
        }
        for named in scope.types.values_mut() {
            named.sort_by_key(|o| start(o.range));
        }
        scope
    }

    /// The outermost item around `range`, which may be its own.
    fn outermost(&self, range: Range) -> Option<&'o Occurrence> {
        self.items.around(range).copied()
    }

    /// The self type of a method in an inherent `impl` block: the last type of that name named before the method
    /// outside any item, which is the one in the `impl` line. Another type of that name may be named earlier, as in
    /// `use crate::shop::Order as ShopOrder;`.
    fn self_type(&self, method: &Occurrence) -> Option<&'o Symbol> {
        let named = self.types.get(method.symbol.inherent_self_type()?)?;
        let before = named.partition_point(|o| start(o.range) < start(method.range));
        named[..before].last().map(|o| &o.symbol)
    }
}

/// Each occurrence that is no definition, with the innermost definition around it, by where they start. Uses do not
/// overlap, as each is a name in the source: a definition that ends before one use ends before every later one.
fn uses(occurrences: &[Occurrence]) -> Vec<(&Occurrence, &Occurrence)> {
    let mut ranges: Vec<(&Occurrence, Range)> = definitions(occurrences).collect();
    ranges.sort_by_key(|(_, r)| (start(*r), Reverse(end(*r))));
    let mut used: Vec<&Occurrence> = occurrences.iter().filter(|o| !o.definition).collect();
    used.sort_by_key(|o| start(o.range));
    let (mut next, mut open, mut found) = (ranges.into_iter().peekable(), Vec::new(), Vec::new());
    for occurrence in used {
        while let Some(definition) = next.next_if(|(_, r)| start(*r) <= start(occurrence.range)) {
            open.push(definition);
        }
        while open.last().is_some_and(|(_, r)| !contains(*r, occurrence.range)) {
            open.pop();
        }
        if let Some((within, _)) = open.last() {
            found.push((occurrence, *within));
        }
    }
    found
}

/// The strongly connected components of `graph` with more than one node (Tarjan's algorithm).
pub(crate) fn cycles(graph: &Graph) -> Vec<Vec<String>> {
    struct Search<'g> {
        graph: &'g Graph,
        index: BTreeMap<&'g str, usize>,
        stack: Vec<&'g str>,
        /// The nodes of `stack`.
        stacked: BTreeSet<&'g str>,
        found: Vec<Vec<String>>,
    }
    impl<'g> Search<'g> {
        fn visit(&mut self, node: &'g str) -> usize {
            let order = self.index.len();
            self.index.insert(node, order);
            self.stack.push(node);
            self.stacked.insert(node);
            let mut low = order;
            for next in self.graph.get(node).into_iter().flat_map(BTreeMap::keys) {
                low = low.min(match self.index.get(next.as_str()) {
                    None => self.visit(next),
                    Some(&o) if self.stacked.contains(next.as_str()) => o,
                    Some(_) => low,
                });
            }
            if low == order {
                let at = self.stack.iter().rposition(|n| *n == node).unwrap_or_default();
                let popped = self.stack.split_off(at);
                for n in &popped {
                    self.stacked.remove(n);
                }
                let mut component: Vec<String> = popped.into_iter().map(str::to_owned).collect();
                if component.len() > 1 {
                    component.sort_unstable();
                    self.found.push(component);
                }
            }
            low
        }
    }
    let mut search =
        Search { graph, index: BTreeMap::new(), stack: Vec::new(), stacked: BTreeSet::new(), found: Vec::new() };
    for node in graph.keys() {
        if !search.index.contains_key(node.as_str()) {
            search.visit(node);
        }
    }
    search.found
}

/// The shortest cycle among the nodes of `component`, as its nodes in order: the first one breadth-first search finds,
/// so the same graph always gives the same cycle.
pub(crate) fn shortest_cycle<'g>(graph: &'g Graph, component: &[String]) -> Vec<&'g str> {
    // The graph's own names, in its order: `cycles` sorts a component as the graph's keys are.
    let members: Vec<&'g str> =
        component.iter().filter_map(|n| graph.get_key_value(n.as_str())).map(|(n, _)| n.as_str()).collect();
    // Each node by its place in `members`: the searches index vectors and never look a name up.
    let place: BTreeMap<&str, usize> = members.iter().enumerate().map(|(i, n)| (*n, i)).collect();
    let uses: Vec<Vec<usize>> =
        members.iter().map(|n| graph[*n].keys().filter_map(|to| place.get(to.as_str()).copied()).collect()).collect();
    let mut users = vec![Vec::new(); members.len()];
    for (from, tos) in uses.iter().enumerate() {
        for &to in tos {
            users[to].push(from);
        }
    }
    // How many nodes inside each node uses and is used by.
    let mut out: Vec<usize> = uses.iter().map(Vec::len).collect();
    let mut into: Vec<usize> = users.iter().map(Vec::len).collect();
    let mut inside = vec![true; members.len()];
    // A node's parent belongs to the search from `searched[node]`: no search clears what the one before left.
    let (mut parents, mut searched) = (vec![0; members.len()], vec![usize::MAX; members.len()]);
    let mut queue = VecDeque::new();
    let mut best: Option<Vec<usize>> = None;
    for first in 0..members.len() {
        if !inside[first] {
            continue;
        }
        // A loop no shorter than the best one found is of no use: the search stops at its length.
        let limit = best.as_ref().map_or(usize::MAX, Vec::len);
        queue.clear();
        queue.push_back((first, 1));
        let found = 'search: loop {
            let Some((node, length)) = queue.pop_front() else { break None };
            if length >= limit {
                break None;
            }
            for &next in uses[node].iter().filter(|&&n| inside[n]) {
                if next == first {
                    break 'search Some(node);
                }
                if searched[next] != first {
                    (searched[next], parents[next]) = (first, node);
                    queue.push_back((next, length + 1));
                }
            }
        };
        if let Some(last) = found {
            let mut cycle = vec![last];
            let mut node = last;
            while node != first {
                node = parents[node];
                cycle.push(node);
            }
            cycle.reverse();
            let two = cycle.len() == 2;
            best = Some(cycle);
            // No loop between two nodes or more is shorter.
            if two {
                break;
            }
        }
        // The search covered every loop through `first`, so it leaves, and with it each node that no longer uses a
        // node inside or is used by none: no loop goes through those. A ring is then one search, not one a node.
        let mut leaving = vec![first];
        while let Some(node) = leaving.pop() {
            if !std::mem::replace(&mut inside[node], false) {
                continue;
            }
            for &to in uses[node].iter().filter(|&&n| inside[n]) {
                into[to] -= 1;
                if into[to] == 0 {
                    leaving.push(to);
                }
            }
            for &from in users[node].iter().filter(|&&n| inside[n]) {
                out[from] -= 1;
                if out[from] == 0 {
                    leaving.push(from);
                }
            }
        }
    }
    best.unwrap_or_default().into_iter().map(|n| members[n]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(edges: &[(&str, &str)]) -> Graph {
        let mut graph = Graph::new();
        for (line, (from, to)) in (1..).zip(edges) {
            add(&mut graph, (*from).into(), (*to).into(), Location { file: "src/lib.rs".into(), line });
        }
        graph
    }

    #[test]
    fn mutual_uses_are_a_cycle() {
        let found = cycles(&graph(&[("a", "b"), ("b", "a"), ("c", "a"), ("b", "d")]));
        assert_eq!(found, [["a", "b"]]);
    }

    #[test]
    fn a_knot_keeps_its_shortest_loop_after_the_first_search() {
        let knot = graph(&[("a", "b"), ("b", "c"), ("c", "d"), ("d", "e"), ("e", "f"), ("f", "a"), ("d", "b")]);
        assert_eq!(shortest_cycle(&knot, &cycles(&knot)[0]), ["b", "c", "d"]);
    }

    #[test]
    fn the_shortest_cycle_of_a_knot() {
        let knot = graph(&[("a", "b"), ("b", "c"), ("c", "d"), ("d", "a"), ("c", "b")]);
        assert_eq!(shortest_cycle(&knot, &cycles(&knot)[0]), ["b", "c"]);
    }

    #[test]
    fn uses_count_and_keep_the_first_place() {
        let uses = graph(&[("a", "b"), ("a", "b")]);
        assert_eq!(uses["a"]["b"], Uses { count: 2, first: Location { file: "src/lib.rs".into(), line: 1 } });
    }

    #[test]
    fn a_method_belongs_to_the_type_of_its_impl_line() {
        let occurrence = |range: Range, symbol: &str, definition: bool, enclosing: Option<Range>| Occurrence {
            range,
            symbol: Symbol::parse(symbol).unwrap(),
            definition,
            enclosing,
            place: Place::Outside,
            foreign: false,
        };
        // use crate::cart::Order as CartOrder;
        // pub struct Order;
        // impl Order {
        //     fn total(&self) {}
        // }
        let occurrences = [
            occurrence([0, 18, 0, 23], "cart/Order#", false, None),
            occurrence([1, 11, 1, 16], "shop/Order#", true, Some([1, 0, 1, 17])),
            occurrence([2, 5, 2, 10], "shop/Order#", false, None),
            occurrence([3, 7, 3, 12], "shop/impl#[Order]total().", true, Some([3, 4, 3, 22])),
        ];
        let ty = Scope::new(&occurrences).self_type(&occurrences[3]).map(ToString::to_string);
        assert_eq!(ty.as_deref(), Some("shop::Order"));
    }
}
