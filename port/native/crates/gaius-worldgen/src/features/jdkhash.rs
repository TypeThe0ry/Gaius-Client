//! mirror-of: java.util.HashSet
//! mirror-of: java.util.HashMap
//!
//! A position-keyed JDK bucket table. List bins preserve tail insertion and split order;
//! tree bins preserve their linked traversal chain while maintaining a red-black search tree.

use crate::features::pos::BlockPos;
use crate::features::random::mutant;

pub trait JdkHashKey: Clone + Eq {
    fn hash_code(&self) -> i32;
    /// Stable fallback used only after raising `tie_break_hit`; Java's identity hash is not portable.
    fn fallback_order(&self, other: &Self) -> std::cmp::Ordering;
}

impl JdkHashKey for BlockPos {
    fn hash_code(&self) -> i32 {
        (self.y.wrapping_add(self.z.wrapping_mul(31)))
            .wrapping_mul(31)
            .wrapping_add(self.x)
    }
    fn fallback_order(&self, other: &Self) -> std::cmp::Ordering {
        (self.x, self.y, self.z).cmp(&(other.x, other.y, other.z))
    }
}

impl JdkHashKey for String {
    fn hash_code(&self) -> i32 {
        self.encode_utf16()
            .fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit)))
    }

    fn fallback_order(&self, other: &Self) -> std::cmp::Ordering {
        self.encode_utf16().cmp(other.encode_utf16())
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct JdkHashCounters {
    pub tree_bins: u64,
    pub resizes: u64,
    pub splits: u64,
    pub tie_break_hit: bool,
}

#[derive(Clone, Debug)]
struct Node<K> {
    key: K,
    hash: u32,
    parent: Option<usize>,
    left: Option<usize>,
    right: Option<usize>,
    red: bool,
}

#[derive(Clone, Debug)]
struct Bin<K> {
    nodes: Vec<Node<K>>,
    order: Vec<usize>,
    root: Option<usize>,
    tree: bool,
}

impl<K> Bin<K> {
    fn list() -> Self {
        Self {
            nodes: Vec::new(),
            order: Vec::new(),
            root: None,
            tree: false,
        }
    }
    fn push_tail(&mut self, key: K, hash: u32) {
        let id = self.nodes.len();
        self.nodes.push(Node {
            key,
            hash,
            parent: None,
            left: None,
            right: None,
            red: false,
        });
        if mutant("hash-insertion-order") {
            self.order.insert(0, id);
        } else {
            self.order.push(id);
        }
    }
}

#[derive(Clone, Debug)]
pub struct JdkHashSet<K> {
    buckets: Option<Vec<Option<Bin<K>>>>,
    size: usize,
    initial_capacity: usize,
    threshold: usize,
    counters: JdkHashCounters,
}

impl<K: JdkHashKey> Default for JdkHashSet<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: JdkHashKey> JdkHashSet<K> {
    pub fn new() -> Self {
        Self {
            buckets: None,
            size: 0,
            initial_capacity: 16,
            threshold: 0,
            counters: JdkHashCounters::default(),
        }
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            buckets: None,
            size: 0,
            initial_capacity: table_size_for(capacity.max(1)),
            threshold: 0,
            counters: JdkHashCounters::default(),
        }
    }

    pub fn len(&self) -> usize {
        self.size
    }
    pub fn is_empty(&self) -> bool {
        self.size == 0
    }
    pub fn counters(&self) -> JdkHashCounters {
        self.counters
    }
    pub fn capacity(&self) -> usize {
        self.buckets.as_ref().map_or(0, Vec::len)
    }

    fn spread(key: &K) -> u32 {
        let hash = key.hash_code() as u32;
        hash ^ (hash >> 16)
    }

    fn allocate(&mut self) {
        if self.buckets.is_none() {
            let capacity = self.initial_capacity.max(16);
            self.buckets = Some((0..capacity).map(|_| None).collect());
            self.threshold = capacity * 3 / 4;
        }
    }

    pub fn contains(&self, key: &K) -> bool {
        let Some(table) = &self.buckets else {
            return false;
        };
        let hash = Self::spread(key);
        table[hash as usize & (table.len() - 1)].as_ref().is_some_and(|bin| {
            bin.order
                .iter()
                .any(|&id| bin.nodes[id].hash == hash && bin.nodes[id].key == *key)
        })
    }

    pub fn insert(&mut self, key: K) -> bool {
        self.allocate();
        let hash = Self::spread(&key);
        let capacity = self.capacity();
        let index = hash as usize & (capacity - 1);
        if let Some(table) = self.buckets.as_mut() {
            if let Some(bin) = table[index].as_mut() {
                if bin
                    .order
                    .iter()
                    .any(|&id| bin.nodes[id].hash == hash && bin.nodes[id].key == key)
                {
                    return false;
                }
                if bin.tree {
                    Self::tree_insert(bin, key, hash, &mut self.counters);
                } else {
                    bin.push_tail(key, hash);
                    // The threshold is checked against the existing bin before insertion;
                    // after the tail append this becomes nine entries.
                    if bin.order.len() > 8 {
                        if capacity >= 64 && !mutant("no-treeify") {
                            Self::treeify(bin, &mut self.counters);
                        } else if capacity < 64 {
                            self.resize();
                        }
                    }
                }
            } else {
                let mut bin = Bin::list();
                bin.push_tail(key, hash);
                table[index] = Some(bin);
            }
        } else {
            return false;
        }
        self.size += 1;
        if self.size > self.threshold {
            self.resize();
        }
        true
    }

    fn resize(&mut self) {
        let old = self.buckets.take().unwrap_or_default();
        let old_capacity = old.len();
        if old_capacity == 0 {
            let capacity = self.initial_capacity.max(16);
            self.threshold = capacity * 3 / 4;
            self.buckets = Some((0..capacity).map(|_| None).collect());
            return;
        }
        if old_capacity >= (1usize << 30) {
            self.buckets = Some(old);
            return;
        }
        let new_capacity = old_capacity * 2;
        let mut table: Vec<Option<Bin<K>>> = (0..new_capacity).map(|_| None).collect();
        for (old_index, bin) in old.into_iter().enumerate() {
            let Some(bin) = bin else {
                continue;
            };
            let mut low = Bin::list();
            let mut high = Bin::list();
            for &id in &bin.order {
                let node = &bin.nodes[id];
                if node.hash as usize & old_capacity == 0 {
                    low.push_tail(node.key.clone(), node.hash);
                } else {
                    high.push_tail(node.key.clone(), node.hash);
                }
            }
            if mutant("split-reverse") {
                low.order.reverse();
                high.order.reverse();
            }
            let was_tree = bin.tree;
            let low_empty = low.order.is_empty();
            let high_empty = high.order.is_empty();
            if was_tree && (low_empty || high_empty) {
                let target = if low_empty { old_index + old_capacity } else { old_index };
                let mut bin = bin;
                if bin.order.len() <= 6 {
                    // HashMap.TreeNode.split: a half with at most UNTREEIFY_THRESHOLD entries becomes a list again
                    bin.tree = false;
                    bin.root = None;
                    for node in &mut bin.nodes {
                        node.left = None;
                        node.right = None;
                        node.parent = None;
                        node.red = false;
                    }
                    self.counters.splits += 1;
                }
                table[target] = Some(bin);
                continue;
            }
            if !low_empty && !high_empty {
                self.counters.splits += 1;
            }
            for (target, mut part) in [(old_index, low), (old_index + old_capacity, high)] {
                if part.order.is_empty() {
                    continue;
                }
                if was_tree && part.order.len() > 6 {
                    part.tree = true;
                    Self::rebuild_tree(&mut part, &mut self.counters, true);
                } else if was_tree {
                    self.counters.splits += 1;
                }
                table[target] = Some(part);
            }
        }
        self.threshold = new_capacity * 3 / 4;
        self.counters.resizes += 1;
        self.buckets = Some(table);
    }

    pub fn remove(&mut self, key: &K) -> bool {
        self.remove_inner(key, true)
    }

    /// Removes keys encountered by an iterator without moving the root ahead of the linked chain.
    pub fn iterator_remove(&mut self, key: &K) -> bool {
        self.remove_inner(key, false)
    }

    fn remove_inner(&mut self, key: &K, movable: bool) -> bool {
        let Some(table) = self.buckets.as_mut() else {
            return false;
        };
        let hash = Self::spread(key);
        let index = hash as usize & (table.len() - 1);
        let Some(bin) = table[index].as_mut() else {
            return false;
        };
        let Some(position) = bin
            .order
            .iter()
            .position(|&id| bin.nodes[id].hash == hash && bin.nodes[id].key == *key)
        else {
            return false;
        };
        let id = bin.order.remove(position);
        self.size -= 1;
        if bin.order.is_empty() {
            table[index] = None;
        } else if bin.tree && mutant("tree-iterator-remove-untreeifies") && bin.order.len() <= 6 {
            // the pre-fix model: a small tree turned back into a list on removal
            bin.tree = false;
            bin.root = None;
        } else if bin.tree {
            Self::remove_tree_node(bin, id, movable, &mut self.counters);
        } else {
            let node = &mut bin.nodes[id];
            node.left = None;
            node.right = None;
            node.parent = None;
        }
        true
    }

    /// `HashMap.TreeNode.removeTreeNode`: the node is already unlinked from the iteration order. With `movable` (a plain
    /// `remove`) a bin whose tree is too small becomes a list and the root moves to the front; an iterator removal keeps
    /// the tree (whatever its size) and the iteration order.
    fn remove_tree_node(bin: &mut Bin<K>, id: usize, movable: bool, counters: &mut JdkHashCounters) {
        let Some(mut root) = bin.root else {
            return;
        };
        if movable {
            let rl = bin.nodes[root].left;
            if bin.nodes[root].right.is_none()
                || rl.is_none()
                || bin.nodes[match rl {
                    Some(v) => v,
                    None => return,
                }]
                .left
                .is_none()
            {
                // untreeify: the linked order stays
                bin.tree = false;
                bin.root = None;
                for node in &mut bin.nodes {
                    node.left = None;
                    node.right = None;
                    node.parent = None;
                    node.red = false;
                }
                counters.splits += 1;
                return;
            }
        }
        let p = id;
        let (pl, pr) = (bin.nodes[p].left, bin.nodes[p].right);
        let replacement;
        if let (Some(pl), Some(pr)) = (pl, pr) {
            let mut s = pr;
            while let Some(sl) = bin.nodes[s].left {
                s = sl;
            }
            let c = bin.nodes[s].red;
            bin.nodes[s].red = bin.nodes[p].red;
            bin.nodes[p].red = c;
            let sr = bin.nodes[s].right;
            let pp = bin.nodes[p].parent;
            if s == pr {
                bin.nodes[p].parent = Some(s);
                bin.nodes[s].right = Some(p);
            } else {
                let sp = bin.nodes[s].parent;
                bin.nodes[p].parent = sp;
                if let Some(sp) = sp {
                    if Some(s) == bin.nodes[sp].left {
                        bin.nodes[sp].left = Some(p);
                    } else {
                        bin.nodes[sp].right = Some(p);
                    }
                }
                bin.nodes[s].right = Some(pr);
                bin.nodes[pr].parent = Some(s);
            }
            bin.nodes[p].left = None;
            bin.nodes[p].right = sr;
            if let Some(sr) = sr {
                bin.nodes[sr].parent = Some(p);
            }
            bin.nodes[s].left = Some(pl);
            bin.nodes[pl].parent = Some(s);
            bin.nodes[s].parent = pp;
            match pp {
                None => root = s,
                Some(pp) => {
                    if Some(p) == bin.nodes[pp].left {
                        bin.nodes[pp].left = Some(s);
                    } else {
                        bin.nodes[pp].right = Some(s);
                    }
                }
            }
            replacement = sr.unwrap_or(p);
        } else if let Some(pl) = pl {
            replacement = pl;
        } else if let Some(pr) = pr {
            replacement = pr;
        } else {
            replacement = p;
        }
        bin.root = Some(root);
        if replacement != p {
            let pp = bin.nodes[p].parent;
            bin.nodes[replacement].parent = pp;
            match pp {
                None => {
                    root = replacement;
                    bin.nodes[replacement].red = false;
                }
                Some(pp) => {
                    if Some(p) == bin.nodes[pp].left {
                        bin.nodes[pp].left = Some(replacement);
                    } else {
                        bin.nodes[pp].right = Some(replacement);
                    }
                }
            }
            bin.nodes[p].left = None;
            bin.nodes[p].right = None;
            bin.nodes[p].parent = None;
        }
        bin.root = Some(root);
        if !bin.nodes[p].red {
            Self::balance_deletion(bin, replacement);
        }
        if replacement == p {
            let pp = bin.nodes[p].parent;
            bin.nodes[p].parent = None;
            if let Some(pp) = pp {
                if Some(p) == bin.nodes[pp].left {
                    bin.nodes[pp].left = None;
                } else if Some(p) == bin.nodes[pp].right {
                    bin.nodes[pp].right = None;
                }
            }
        }
        if movable {
            Self::promote_root(bin);
        }
    }

    /// `HashMap.TreeNode.balanceDeletion` (the root lives in `bin.root`, which the rotations update).
    fn balance_deletion(bin: &mut Bin<K>, start: usize) {
        let mut x = Some(start);
        loop {
            let root = bin.root;
            let Some(xi) = x else {
                return;
            };
            if Some(xi) == root {
                return;
            }
            let Some(mut xp) = bin.nodes[xi].parent else {
                bin.nodes[xi].red = false;
                return;
            };
            if bin.nodes[xi].red {
                bin.nodes[xi].red = false;
                return;
            }
            if bin.nodes[xp].left == Some(xi) {
                let mut xpr = bin.nodes[xp].right;
                if is_red(bin, xpr) {
                    let Some(r) = xpr else {
                        return;
                    };
                    bin.nodes[r].red = false;
                    bin.nodes[xp].red = true;
                    Self::rotate_left(bin, xp);
                    match bin.nodes[xi].parent {
                        Some(np) => {
                            xp = np;
                            xpr = bin.nodes[np].right;
                        }
                        None => xpr = None,
                    }
                }
                match xpr {
                    None => x = Some(xp),
                    Some(xr) => {
                        let (sl, sr) = (bin.nodes[xr].left, bin.nodes[xr].right);
                        if !is_red(bin, sr) && !is_red(bin, sl) {
                            bin.nodes[xr].red = true;
                            x = Some(xp);
                        } else {
                            let mut xr = xr;
                            if !is_red(bin, sr) {
                                if let Some(sl) = sl {
                                    bin.nodes[sl].red = false;
                                }
                                bin.nodes[xr].red = true;
                                Self::rotate_right(bin, xr);
                                match bin.nodes[xi].parent {
                                    Some(np) => {
                                        xp = np;
                                        match bin.nodes[np].right {
                                            Some(n) => xr = n,
                                            None => {
                                                bin.nodes[xp].red = false;
                                                Self::rotate_left(bin, xp);
                                                x = bin.root;
                                                continue;
                                            }
                                        }
                                    }
                                    None => {
                                        x = bin.root;
                                        continue;
                                    }
                                }
                            }
                            bin.nodes[xr].red = bin.nodes[xp].red;
                            if let Some(sr) = bin.nodes[xr].right {
                                bin.nodes[sr].red = false;
                            }
                            bin.nodes[xp].red = false;
                            Self::rotate_left(bin, xp);
                            x = bin.root;
                        }
                    }
                }
            } else {
                let mut xpl = bin.nodes[xp].left;
                if is_red(bin, xpl) {
                    let Some(l) = xpl else {
                        return;
                    };
                    bin.nodes[l].red = false;
                    bin.nodes[xp].red = true;
                    Self::rotate_right(bin, xp);
                    match bin.nodes[xi].parent {
                        Some(np) => {
                            xp = np;
                            xpl = bin.nodes[np].left;
                        }
                        None => xpl = None,
                    }
                }
                match xpl {
                    None => x = Some(xp),
                    Some(xl) => {
                        let (sl, sr) = (bin.nodes[xl].left, bin.nodes[xl].right);
                        if !is_red(bin, sl) && !is_red(bin, sr) {
                            bin.nodes[xl].red = true;
                            x = Some(xp);
                        } else {
                            let mut xl = xl;
                            if !is_red(bin, sl) {
                                if let Some(sr) = sr {
                                    bin.nodes[sr].red = false;
                                }
                                bin.nodes[xl].red = true;
                                Self::rotate_left(bin, xl);
                                match bin.nodes[xi].parent {
                                    Some(np) => {
                                        xp = np;
                                        match bin.nodes[np].left {
                                            Some(n) => xl = n,
                                            None => {
                                                bin.nodes[xp].red = false;
                                                Self::rotate_right(bin, xp);
                                                x = bin.root;
                                                continue;
                                            }
                                        }
                                    }
                                    None => {
                                        x = bin.root;
                                        continue;
                                    }
                                }
                            }
                            bin.nodes[xl].red = bin.nodes[xp].red;
                            if let Some(sl) = bin.nodes[xl].left {
                                bin.nodes[sl].red = false;
                            }
                            bin.nodes[xp].red = false;
                            Self::rotate_right(bin, xp);
                            x = bin.root;
                        }
                    }
                }
            }
        }
    }

    pub fn clear(&mut self) {
        if let Some(table) = &mut self.buckets {
            table.iter_mut().for_each(|slot| *slot = None);
        }
        self.size = 0;
    }

    pub fn iter(&self) -> impl Iterator<Item = &K> {
        self.buckets
            .iter()
            .flat_map(|table| table.iter())
            .filter_map(Option::as_ref)
            .flat_map(|bin| bin.order.iter().map(|&id| &bin.nodes[id].key))
    }

    pub fn add_all(&mut self, values: impl IntoIterator<Item = K>) -> bool {
        let mut changed = false;
        for value in values {
            changed |= self.insert(value);
        }
        changed
    }

    fn treeify(bin: &mut Bin<K>, counters: &mut JdkHashCounters) {
        bin.tree = true;
        Self::rebuild_tree(bin, counters, true);
        counters.tree_bins += 1;
    }

    fn rebuild_tree(bin: &mut Bin<K>, counters: &mut JdkHashCounters, promote: bool) {
        bin.root = None;
        for node in &mut bin.nodes {
            node.left = None;
            node.right = None;
            node.parent = None;
            node.red = false;
        }
        let order = bin.order.clone();
        for id in order {
            Self::tree_insert_existing(bin, id, counters);
        }
        if promote {
            Self::promote_root(bin);
        }
    }

    fn tree_insert(bin: &mut Bin<K>, key: K, hash: u32, counters: &mut JdkHashCounters) {
        let id = bin.nodes.len();
        bin.nodes.push(Node {
            key,
            hash,
            parent: None,
            left: None,
            right: None,
            red: true,
        });
        let mut parent = None;
        let mut cursor = bin.root;
        let mut dir = std::cmp::Ordering::Equal;
        while let Some(at) = cursor {
            parent = Some(at);
            dir = compare_nodes(&bin.nodes[id], &bin.nodes[at], counters);
            cursor = if dir != std::cmp::Ordering::Greater {
                bin.nodes[at].left
            } else {
                bin.nodes[at].right
            };
        }
        bin.nodes[id].parent = parent;
        if let Some(parent_id) = parent {
            if dir != std::cmp::Ordering::Greater {
                bin.nodes[parent_id].left = Some(id);
            } else {
                bin.nodes[parent_id].right = Some(id);
            }
            let insert_after = bin
                .order
                .iter()
                .position(|&entry| entry == parent_id)
                .map_or(bin.order.len(), |position| position + 1);
            bin.order.insert(insert_after, id);
            Self::fix_after_insert(bin, id);
        } else {
            bin.nodes[id].red = false;
            bin.root = Some(id);
            bin.order.insert(0, id);
        }
        Self::promote_root(bin);
    }

    fn tree_insert_existing(bin: &mut Bin<K>, id: usize, counters: &mut JdkHashCounters) {
        if bin.root.is_none() {
            bin.nodes[id].red = false;
            bin.root = Some(id);
            return;
        }
        let mut parent = None;
        let mut cursor = bin.root;
        let mut dir = std::cmp::Ordering::Equal;
        while let Some(at) = cursor {
            parent = Some(at);
            dir = compare_nodes(&bin.nodes[id], &bin.nodes[at], counters);
            cursor = if dir != std::cmp::Ordering::Greater {
                bin.nodes[at].left
            } else {
                bin.nodes[at].right
            };
        }
        let Some(parent) = parent else {
            return;
        };
        bin.nodes[id].parent = Some(parent);
        bin.nodes[id].red = true;
        if dir != std::cmp::Ordering::Greater {
            bin.nodes[parent].left = Some(id);
        } else {
            bin.nodes[parent].right = Some(id);
        }
        Self::fix_after_insert(bin, id);
    }

    fn fix_after_insert(bin: &mut Bin<K>, mut node: usize) {
        while Some(node) != bin.root && is_red(bin, bin.nodes[node].parent) {
            let Some(parent) = bin.nodes[node].parent else {
                return;
            };
            let Some(grand) = bin.nodes[parent].parent else {
                return;
            };
            if Some(parent) == bin.nodes[grand].left {
                let uncle = bin.nodes[grand].right;
                if is_red(bin, uncle) {
                    bin.nodes[parent].red = false;
                    let Some(uncle) = uncle else {
                        return;
                    };
                    bin.nodes[uncle].red = false;
                    bin.nodes[grand].red = true;
                    node = grand;
                } else {
                    if Some(node) == bin.nodes[parent].right {
                        node = parent;
                        Self::rotate_left(bin, node);
                    }
                    let Some(parent) = bin.nodes[node].parent else {
                        return;
                    };
                    let Some(grand) = bin.nodes[parent].parent else {
                        return;
                    };
                    bin.nodes[parent].red = false;
                    bin.nodes[grand].red = true;
                    Self::rotate_right(bin, grand);
                }
            } else {
                let uncle = bin.nodes[grand].left;
                if is_red(bin, uncle) {
                    bin.nodes[parent].red = false;
                    let Some(uncle) = uncle else {
                        return;
                    };
                    bin.nodes[uncle].red = false;
                    bin.nodes[grand].red = true;
                    node = grand;
                } else {
                    if Some(node) == bin.nodes[parent].left {
                        node = parent;
                        Self::rotate_right(bin, node);
                    }
                    let Some(parent) = bin.nodes[node].parent else {
                        return;
                    };
                    let Some(grand) = bin.nodes[parent].parent else {
                        return;
                    };
                    bin.nodes[parent].red = false;
                    bin.nodes[grand].red = true;
                    Self::rotate_left(bin, grand);
                }
            }
        }
        if let Some(root) = bin.root {
            bin.nodes[root].red = false;
        }
    }

    fn rotate_left(bin: &mut Bin<K>, pivot: usize) {
        let Some(child) = bin.nodes[pivot].right else {
            return;
        };
        bin.nodes[pivot].right = bin.nodes[child].left;
        if let Some(left) = bin.nodes[child].left {
            bin.nodes[left].parent = Some(pivot);
        }
        bin.nodes[child].parent = bin.nodes[pivot].parent;
        if let Some(parent) = bin.nodes[pivot].parent {
            if Some(pivot) == bin.nodes[parent].left {
                bin.nodes[parent].left = Some(child);
            } else {
                bin.nodes[parent].right = Some(child);
            }
        } else {
            bin.root = Some(child);
        }
        bin.nodes[child].left = Some(pivot);
        bin.nodes[pivot].parent = Some(child);
    }

    fn rotate_right(bin: &mut Bin<K>, pivot: usize) {
        let Some(child) = bin.nodes[pivot].left else {
            return;
        };
        bin.nodes[pivot].left = bin.nodes[child].right;
        if let Some(right) = bin.nodes[child].right {
            bin.nodes[right].parent = Some(pivot);
        }
        bin.nodes[child].parent = bin.nodes[pivot].parent;
        if let Some(parent) = bin.nodes[pivot].parent {
            if Some(pivot) == bin.nodes[parent].right {
                bin.nodes[parent].right = Some(child);
            } else {
                bin.nodes[parent].left = Some(child);
            }
        } else {
            bin.root = Some(child);
        }
        bin.nodes[child].right = Some(pivot);
        bin.nodes[pivot].parent = Some(child);
    }

    fn promote_root(bin: &mut Bin<K>) {
        if mutant("tree-root-not-front") {
            return;
        }
        let Some(root) = bin.root else {
            return;
        };
        if bin.order.first().copied() == Some(root) {
            return;
        }
        if let Some(index) = bin.order.iter().position(|&id| id == root) {
            bin.order.remove(index);
        }
        bin.order.insert(0, root);
    }
}

fn compare_nodes<K: JdkHashKey>(left: &Node<K>, right: &Node<K>, counters: &mut JdkHashCounters) -> std::cmp::Ordering {
    match left.hash.cmp(&right.hash) {
        std::cmp::Ordering::Equal => {
            counters.tie_break_hit = true;
            left.key.fallback_order(&right.key)
        }
        order => order,
    }
}

fn is_red<K>(bin: &Bin<K>, node: Option<usize>) -> bool {
    node.is_some_and(|id| bin.nodes[id].red)
}

fn table_size_for(capacity: usize) -> usize {
    let value = capacity.saturating_sub(1);
    let value = value | value >> 1 | value >> 2 | value >> 4 | value >> 8 | value >> 16;
    if usize::BITS > 32 {
        (value | value >> 32).saturating_add(1).min(1 << 30)
    } else {
        value.saturating_add(1).min(1 << 30)
    }
}

pub fn union_order<K: JdkHashKey>(first: &JdkHashSet<K>, second: &JdkHashSet<K>) -> Vec<K> {
    let mut result: Vec<K> = first.iter().cloned().collect();
    let mut second_only: Vec<K> = second.iter().filter(|key| !first.contains(key)).cloned().collect();
    if mutant("union-order") {
        second_only.reverse();
    }
    result.extend(second_only);
    result
}

pub fn stable_sort_y<K>(values: &mut [K], y: impl Fn(&K) -> i32) {
    values.sort_by_key(y);
}

pub fn identity_key_hash(pos: BlockPos) -> u32 {
    JdkHashSet::<BlockPos>::spread(&pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn java_compound_bytes(keys: &[String], order: impl Iterator<Item = String>) -> Vec<u8> {
        fn write_utf(text: &str, out: &mut Vec<u8>) {
            assert!(text.is_ascii());
            out.extend_from_slice(&(text.len() as u16).to_be_bytes());
            out.extend_from_slice(text.as_bytes());
        }

        let mut out = vec![10];
        write_utf("", &mut out);
        for key in order {
            out.push(12);
            write_utf(&key, &mut out);
            out.extend_from_slice(&1i32.to_be_bytes());
            let insertion_index = keys.iter().position(|inserted| inserted == &key).unwrap() as i64;
            out.extend_from_slice(&insertion_index.to_be_bytes());
        }
        out.push(0);
        out
    }

    fn hex(bytes: &[u8]) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut out = String::with_capacity(bytes.len() * 2);
        for &byte in bytes {
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0x0f) as usize] as char);
        }
        out
    }

    #[test]
    fn string_keys_match_vanilla_hashmap_compound_nbt_vectors() {
        let fixture = include_str!("../../../../fixtures/26.3/features/wp5/jdkhash-nbt-vectors.tsv");
        let mut cases = 0;
        for line in fixture.lines() {
            let fields: Vec<_> = line.split('\t').collect();
            assert_eq!(fields.len(), 4, "malformed JVM fixture row: {line}");
            let inserted: Vec<String> = fields[1].split(',').map(str::to_owned).collect();
            let expected_order: Vec<_> = fields[2].split(',').collect();
            let mut set = JdkHashSet::new();
            for key in &inserted {
                set.insert(key.clone());
            }
            let actual_order: Vec<_> = set.iter().cloned().collect();
            assert_eq!(
                actual_order.iter().map(String::as_str).collect::<Vec<_>>(),
                expected_order,
                "JVM key iteration for {}",
                fields[0]
            );
            let bytes = java_compound_bytes(&inserted, actual_order.into_iter());
            assert_eq!(hex(&bytes), fields[3], "JVM NBT bytes for {}", fields[0]);
            match fields[0] {
                "collision-tree" => {
                    assert!(set.counters().resizes >= 2);
                    assert!(set.counters().tree_bins > 0);
                }
                "resize-boundary" => assert!(set.counters().resizes > 0),
                other => panic!("unknown JVM fixture case {other}"),
            }
            cases += 1;
        }
        assert_eq!(cases, 2);
    }

    #[test]
    fn list_bins_keep_table_and_tail_insertion_order() {
        let mut set = JdkHashSet::new();
        let keys = [BlockPos::new(1, 0, 0), BlockPos::new(17, 0, 0), BlockPos::new(33, 0, 0)];
        for key in keys {
            set.insert(key);
        }
        assert_eq!(set.iter().count(), 3);
        assert_eq!(set.len(), 3);
        assert!(set.iter().all(|key| set.contains(key)));
        assert_eq!(set.iter().map(|key| key.x).collect::<Vec<_>>(), [1, 17, 33]);
    }

    #[test]
    fn tree_bin_keeps_linked_iteration_and_reports_identity_ties() {
        let mut set = JdkHashSet::new();
        for x in 1..=80 {
            set.insert(BlockPos::new(x * 64, 0, 0));
        }
        assert!(set.counters().tree_bins > 0);
        assert!(set
            .buckets
            .as_ref()
            .unwrap()
            .iter()
            .flatten()
            .filter(|bin| bin.tree)
            .all(|bin| bin.order.first().copied() == bin.root));
        let keys: Vec<_> = set.iter().copied().collect();
        for key in keys.iter().step_by(3) {
            set.iterator_remove(key);
        }
        assert!(set.len() < 80);
    }

    #[test]
    fn tree_split_rebuild_promotes_each_new_root_to_iteration_front() {
        let mut set = JdkHashSet::with_capacity(64);
        for offset in (0..7)
            .map(|index| index * 128)
            .chain((0..7).map(|index| 64 + index * 128))
        {
            set.insert(BlockPos::new(offset, 0, 0));
        }
        assert!(set.capacity() >= 64);
        assert!(set.buckets.as_ref().unwrap()[0].as_ref().unwrap().tree);
        let before = set.buckets.as_ref().unwrap()[0]
            .as_ref()
            .unwrap()
            .order
            .iter()
            .map(|&id| {
                let node = &set.buckets.as_ref().unwrap()[0].as_ref().unwrap().nodes[id];
                (node.key, node.hash)
            })
            .collect::<Vec<_>>();

        // Fill to the old threshold without touching the split bin, then resize
        // so that its seven low and seven high entries each remain tree bins.
        let mut candidate = 1;
        while set.len() < 48 {
            let key = BlockPos::new(candidate, 1, 0);
            candidate += 1;
            if JdkHashSet::<BlockPos>::spread(&key) & 63 != 0 {
                set.insert(key);
            }
        }
        set.insert(BlockPos::new(10_000, 1, 0));
        assert!(set.capacity() >= 128);
        assert!(set.counters().splits > 0);
        let table = set.buckets.as_ref().unwrap();
        for (index, bit) in [(0, 0usize), (64, 64usize)] {
            let bin = table[index].as_ref().unwrap();
            assert!(bin.tree);
            assert_eq!(bin.order.first().copied(), bin.root);
            let mut expected: Vec<_> = before
                .iter()
                .filter(|(_, hash)| (*hash as usize & 64) == bit)
                .map(|(key, _)| *key)
                .collect();
            expected.retain(|key| *key != bin.nodes[bin.root.unwrap()].key);
            let mut actual: Vec<_> = bin.order.iter().map(|&id| bin.nodes[id].key).collect();
            assert_eq!(actual.remove(0), bin.nodes[bin.root.unwrap()].key);
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn equal_hash_collision_sets_raise_the_nondeterminism_flag() {
        let mut cases = 0;
        for common_hash in 0..1_000 {
            let mut set = JdkHashSet::with_capacity(64);
            for y in 0..9 {
                set.insert(BlockPos::new(common_hash - 31 * y, y, 0));
            }
            assert!(set.counters().tie_break_hit, "case {common_hash}");
            cases += 1;
        }
        assert_eq!(cases, 1_000);
    }

    #[test]
    fn union_emits_first_then_new_second_entries() {
        let mut a = JdkHashSet::new();
        let mut b = JdkHashSet::new();
        for x in [1, 2, 3] {
            a.insert(BlockPos::new(x, 0, 0));
        }
        for x in [3, 4, 5] {
            b.insert(BlockPos::new(x, 0, 0));
        }
        let union = union_order(&a, &b);
        assert_eq!(union.iter().map(|key| key.x).collect::<Vec<_>>(), [1, 2, 3, 4, 5]);
        assert!(a.iter().all(|key| union.contains(key)));
    }

    /// Writes random operation sequences (adds, plain removes, removal of the first element of the iteration) over
    /// colliding block positions with the iteration order the model gives after every few operations to
    /// `GAIUS_WP5_JDKHASH_OUT`; `golden/features/wp5/SetDiff.java` replays them on `java.util.HashSet`.
    /// `GAIUS_WP5_JDKHASH_SEQS` sets the number of sequences (default 300). Sequences that hit an equal-hash tie are
    /// dropped (their order is identity-hash dependent in Java).
    #[test]
    #[ignore]
    fn jdkhash_operation_sequences_for_the_java_replay() {
        let Ok(out) = std::env::var("GAIUS_WP5_JDKHASH_OUT") else {
            return;
        };
        let seqs: usize = std::env::var("GAIUS_WP5_JDKHASH_SEQS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(300);
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % n as u64) as usize
        };
        let mut text = String::new();
        let mut kept = 0;
        for _ in 0..seqs {
            // the key pool: positions that share low hash bits (multiples of 64 in x) and some that do not
            let mode = next(3);
            let pool: Vec<BlockPos> = (0..60)
                .map(|k| match mode {
                    0 => BlockPos::new(64 * k, 5, 7),
                    1 => BlockPos::new(64 * (k % 20) + 32 * (k / 20), k / 7, 3),
                    _ => BlockPos::new(next(40) as i32 - 20, next(30) as i32, next(40) as i32 - 20),
                })
                .collect();
            let mut set = JdkHashSet::new();
            let mut lines = String::from("S\n");
            let ops = 20 + next(200);
            for n in 0..ops {
                match next(10) {
                    0..=5 => {
                        let p = pool[next(pool.len())];
                        set.insert(p);
                        lines.push_str(&format!("A {} {} {}\n", p.x, p.y, p.z));
                    }
                    6 => {
                        let p = pool[next(pool.len())];
                        set.remove(&p);
                        lines.push_str(&format!("R {} {} {}\n", p.x, p.y, p.z));
                    }
                    _ => {
                        let first = set.iter().next().cloned();
                        if let Some(p) = first {
                            set.iterator_remove(&p);
                            lines.push_str("I\n");
                        }
                    }
                }
                if n % 7 == 6 || n + 1 == ops {
                    lines.push('O');
                    for p in set.iter() {
                        lines.push_str(&format!(" {},{},{}", p.x, p.y, p.z));
                    }
                    lines.push('\n');
                }
            }
            if !set.counters().tie_break_hit {
                text.push_str(&lines);
                kept += 1;
            }
        }
        std::fs::write(&out, text).unwrap();
        eprintln!("{kept} of {seqs} sequences written");
    }

    /// Operation sequences with the iteration orders `java.util.HashSet` gave (checked by `SetDiff.java`, 0 mismatches):
    /// adds, plain removes and iterator removals over colliding positions, which grow, treeify, split and shrink bins.
    #[test]
    fn operation_sequences_iterate_in_the_order_java_hashset_does() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/26.3/features/wp5/jdkhash-ops.txt");
        let text = std::fs::read_to_string(path).unwrap();
        let mut set: JdkHashSet<BlockPos> = JdkHashSet::new();
        let (mut checks, mut trees) = (0, 0u64);
        for line in text.lines() {
            let t: Vec<&str> = line.split(' ').collect();
            let pos = |at: usize| {
                BlockPos::new(
                    t[at].parse().unwrap(),
                    t[at + 1].parse().unwrap(),
                    t[at + 2].parse().unwrap(),
                )
            };
            match t[0] {
                "S" => {
                    trees += set.counters().tree_bins;
                    set = JdkHashSet::new();
                }
                "A" => {
                    set.insert(pos(1));
                }
                "R" => {
                    set.remove(&pos(1));
                }
                "I" => {
                    let first = set.iter().next().cloned();
                    if let Some(p) = first {
                        set.iterator_remove(&p);
                    }
                }
                _ => {
                    let have: Vec<String> = set.iter().map(|p| format!("{},{},{}", p.x, p.y, p.z)).collect();
                    assert_eq!(have.join(" "), t[1..].join(" "), "order after {checks} checks");
                    checks += 1;
                }
            }
        }
        assert!(checks > 1000 && trees > 20, "{checks} checks, {trees} tree bins");
    }
}
