//! Fast 6D Climate R-tree matching `net.minecraft.world.level.biome.Climate$RTree`.
//!
//! Finds the exact minimum-fitness [`ClimateEntry`] among thousands of 6D hyperboxes in
//! ~15–25 box evaluations instead of a full linear scan.

use crate::biome_table::ClimateEntry;

const MAX_CHILDREN: usize = 6;
const DIMS: usize = 7; // temp, humid, cont, eros, depth, weird, offset

#[derive(Debug, Clone)]
enum Node {
    Leaf {
        bounds: [[i64; 2]; DIMS],
        biome_id: u16,
    },
    Branch {
        bounds: [[i64; 2]; DIMS],
        children: Vec<Node>,
    },
}

impl Node {
    fn bounds(&self) -> &[[i64; 2]; DIMS] {
        match self {
            Self::Leaf { bounds, .. } | Self::Branch { bounds, .. } => bounds,
        }
    }

    #[inline]
    fn distance(&self, target: &[i64; DIMS]) -> i64 {
        let b = self.bounds();
        let mut sum: i64 = 0;
        for i in 0..DIMS {
            let v = target[i];
            let d = if v < b[i][0] {
                b[i][0] - v
            } else if v > b[i][1] {
                v - b[i][1]
            } else {
                0
            };
            sum = sum.saturating_add(d.saturating_mul(d));
        }
        sum
    }
}

/// Immutable 6D+offset Climate R-tree (`Send + Sync`).
#[derive(Debug, Clone)]
pub struct ClimateRTree {
    root: Node,
}

impl ClimateRTree {
    /// Builds an R-tree from `entries`.
    ///
    /// # Panics
    ///
    /// Panics if `entries` is empty.
    pub fn build(entries: &[ClimateEntry]) -> Self {
        assert!(
            !entries.is_empty(),
            "ClimateRTree requires at least one entry"
        );
        let leaves: Vec<Node> = entries
            .iter()
            .map(|e| Node::Leaf {
                bounds: [
                    e.temp,
                    e.humid,
                    e.cont,
                    e.eros,
                    e.depth,
                    e.weird,
                    [e.offset, e.offset],
                ],
                biome_id: e.biome_id,
            })
            .collect();
        let root = build_node(leaves);
        Self { root }
    }

    /// Finds the exact minimum-fitness biome id for the quantized climate target.
    #[inline]
    pub fn search(&self, target: [i64; DIMS]) -> u16 {
        let mut best_dist = i64::MAX;
        let mut best_biome = 0u16;
        search_node(&self.root, &target, &mut best_dist, &mut best_biome);
        best_biome
    }
}

fn search_node(node: &Node, target: &[i64; DIMS], best_dist: &mut i64, best_biome: &mut u16) {
    match node {
        Node::Leaf { biome_id, .. } => {
            let d = node.distance(target);
            if d < *best_dist {
                *best_dist = d;
                *best_biome = *biome_id;
            }
        }
        Node::Branch { children, .. } => {
            for child in children {
                let d = child.distance(target);
                if d < *best_dist {
                    search_node(child, target, best_dist, best_biome);
                    if *best_dist == 0 {
                        return;
                    }
                }
            }
        }
    }
}

fn build_node(mut nodes: Vec<Node>) -> Node {
    if nodes.len() == 1 {
        return nodes.pop().expect("len == 1");
    }
    if nodes.len() <= MAX_CHILDREN {
        sort_by_dim(&mut nodes, 0, true);
        let bounds = union_bounds(&nodes);
        return Node::Branch {
            bounds,
            children: nodes,
        };
    }

    // Choose split dimension minimizing total child bounding-box cost (same heuristic as vanilla).
    let mut best_cost = i128::MAX;
    let mut best_dim = 0usize;
    let mut best_buckets: Vec<Vec<Node>> = Vec::new();

    for dim in 0..DIMS {
        sort_by_dim(&mut nodes, dim, false);
        let buckets = bucketize(&nodes);
        let cost: i128 = buckets.iter().map(|b| box_cost(&union_bounds(b))).sum();
        if cost < best_cost {
            best_cost = cost;
            best_dim = dim;
            best_buckets = buckets;
        }
    }

    let _ = best_dim;
    let mut children: Vec<Node> = best_buckets.into_iter().map(build_node).collect();
    sort_by_dim(&mut children, 0, true);
    let bounds = union_bounds(&children);
    Node::Branch { bounds, children }
}

fn bucketize(nodes: &[Node]) -> Vec<Vec<Node>> {
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    let f = (MAX_CHILDREN as f64).powf(
        ((nodes.len() as f64) - 0.01)
            .log(MAX_CHILDREN as f64)
            .floor(),
    ) as usize;
    let bucket_size = f.max(1);
    let mut buckets = Vec::new();
    for chunk in nodes.chunks(bucket_size) {
        buckets.push(chunk.to_vec());
    }
    buckets
}

fn sort_by_dim(nodes: &mut [Node], dim: usize, abs_center: bool) {
    nodes.sort_by_key(|n| {
        let b = n.bounds()[dim];
        let mid = b[0].saturating_add(b[1]);
        if abs_center { mid.abs() } else { mid }
    });
}

fn union_bounds(nodes: &[Node]) -> [[i64; 2]; DIMS] {
    let mut out = [[i64::MAX, i64::MIN]; DIMS];
    for n in nodes {
        let b = n.bounds();
        for i in 0..DIMS {
            out[i][0] = out[i][0].min(b[i][0]);
            out[i][1] = out[i][1].max(b[i][1]);
        }
    }
    out
}

fn box_cost(bounds: &[[i64; 2]; DIMS]) -> i128 {
    let mut sum: i128 = 0;
    for b in bounds {
        sum += i128::from(b[1]).saturating_sub(i128::from(b[0])).abs();
    }
    sum
}
