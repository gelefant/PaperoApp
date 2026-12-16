use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CitationGraphLayoutMode {
    Chronological,
    Abstract,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphLayoutNodeInput {
    pub document_id: i64,
    pub year: Option<i64>,
    pub in_degree: usize,
    pub out_degree: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphLayoutEdgeInput {
    pub source_doc_id: i64,
    pub target_doc_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphLayoutNodePos {
    pub document_id: i64,
    pub x: f64,
    pub y: f64,
    pub r: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphLayoutYearTick {
    pub year: i64,
    pub x: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CitationGraphLayoutResult {
    pub width: f64,
    pub height: f64,
    pub nodes: Vec<GraphLayoutNodePos>,
    pub year_ticks: Vec<GraphLayoutYearTick>,
}

const PAD_X: f64 = 96.0;
const PAD_TOP: f64 = 68.0;
const PAD_BOT: f64 = 78.0;

#[derive(Clone, Copy)]
struct Body {
    x: f64,
    y: f64,
    r: f64,
    mass: f64,
}

struct QuadNode {
    cx: f64,
    cy: f64,
    half: f64,
    mass: f64,
    com_x: f64,
    com_y: f64,
    /// `Some(idx)` when leaf holding single body; `None` when empty or internal.
    body_idx: Option<usize>,
    /// Children indices `[NW, NE, SW, SE]`, `0` means empty.
    children: [usize; 4],
    is_internal: bool,
}

impl QuadNode {
    fn new(cx: f64, cy: f64, half: f64) -> Self {
        Self {
            cx,
            cy,
            half,
            mass: 0.0,
            com_x: 0.0,
            com_y: 0.0,
            body_idx: None,
            children: [0; 4],
            is_internal: false,
        }
    }

    fn quadrant(&self, x: f64, y: f64) -> usize {
        let east = usize::from(x >= self.cx);
        let south = usize::from(y >= self.cy);
        (south << 1) | east
    }

    fn child_center(&self, q: usize) -> (f64, f64) {
        let qh = self.half * 0.5;
        let dx = if (q & 1) != 0 { qh } else { -qh };
        let dy = if (q & 2) != 0 { qh } else { -qh };
        (self.cx + dx, self.cy + dy)
    }
}

struct BarnesHutTree {
    nodes: Vec<QuadNode>,
}

impl BarnesHutTree {
    fn build(bodies: &[Body]) -> Self {
        if bodies.is_empty() {
            return Self { nodes: Vec::new() };
        }
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for b in bodies {
            if b.x < min_x {
                min_x = b.x;
            }
            if b.x > max_x {
                max_x = b.x;
            }
            if b.y < min_y {
                min_y = b.y;
            }
            if b.y > max_y {
                max_y = b.y;
            }
        }
        let cx = (min_x + max_x) * 0.5;
        let cy = (min_y + max_y) * 0.5;
        let half = ((max_x - min_x).max(max_y - min_y) * 0.55).max(16.0);

        let mut tree = Self {
            nodes: Vec::with_capacity(bodies.len() * 2 + 16),
        };
        tree.nodes.push(QuadNode::new(cx, cy, half));
        for (idx, b) in bodies.iter().enumerate() {
            tree.insert(0, idx, b.x, b.y, b.mass, bodies, 0);
        }
        tree
    }

    #[allow(clippy::too_many_arguments)]
    fn insert(
        &mut self,
        node_idx: usize,
        body_idx: usize,
        x: f64,
        y: f64,
        mass: f64,
        bodies: &[Body],
        depth: u32,
    ) {
        let prev_mass = self.nodes[node_idx].mass;
        let next_mass = prev_mass + mass;
        self.nodes[node_idx].com_x =
            (self.nodes[node_idx].com_x * prev_mass + x * mass) / next_mass;
        self.nodes[node_idx].com_y =
            (self.nodes[node_idx].com_y * prev_mass + y * mass) / next_mass;
        self.nodes[node_idx].mass = next_mass;

        // Depth cap prevents infinite subdivision on coincident coordinates.
        if depth >= 16 {
            return;
        }

        if !self.nodes[node_idx].is_internal {
            if let Some(existing_idx) = self.nodes[node_idx].body_idx.take() {
                self.nodes[node_idx].is_internal = true;
                let eb = bodies[existing_idx];
                self.insert_into_child(node_idx, existing_idx, eb.x, eb.y, eb.mass, bodies, depth);
                self.insert_into_child(node_idx, body_idx, x, y, mass, bodies, depth);
            } else {
                self.nodes[node_idx].body_idx = Some(body_idx);
            }
        } else {
            self.insert_into_child(node_idx, body_idx, x, y, mass, bodies, depth);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_into_child(
        &mut self,
        parent_idx: usize,
        body_idx: usize,
        x: f64,
        y: f64,
        mass: f64,
        bodies: &[Body],
        depth: u32,
    ) {
        let q = self.nodes[parent_idx].quadrant(x, y);
        let child_idx = if self.nodes[parent_idx].children[q] == 0 {
            let (ccx, ccy) = self.nodes[parent_idx].child_center(q);
            let chalf = self.nodes[parent_idx].half * 0.5;
            let new_idx = self.nodes.len();
            self.nodes.push(QuadNode::new(ccx, ccy, chalf));
            self.nodes[parent_idx].children[q] = new_idx;
            new_idx
        } else {
            self.nodes[parent_idx].children[q]
        };
        self.insert(child_idx, body_idx, x, y, mass, bodies, depth + 1);
    }

    fn accumulate_repulsion(
        &self,
        body_idx: usize,
        bx: f64,
        by: f64,
        strength: f64,
        theta_sq: f64,
        softening_sq: f64,
    ) -> (f64, f64) {
        if self.nodes.is_empty() {
            return (0.0, 0.0);
        }
        let mut fx = 0.0;
        let mut fy = 0.0;
        let mut stack = [0usize; 64];
        let mut sp = 1usize;
        stack[0] = 0;

        while sp > 0 {
            sp -= 1;
            let n = &self.nodes[stack[sp]];
            if n.mass <= 0.0 {
                continue;
            }
            if !n.is_internal && n.body_idx == Some(body_idx) {
                continue;
            }
            let dx = bx - n.com_x;
            let dy = by - n.com_y;
            let dist_sq = dx * dx + dy * dy + softening_sq;
            let size = n.half * 2.0;

            if !n.is_internal || (size * size) < theta_sq * dist_sq {
                let inv_dist = 1.0 / dist_sq.sqrt();
                let f = (strength * n.mass) / dist_sq;
                fx += dx * inv_dist * f;
                fy += dy * inv_dist * f;
            } else {
                for &ch in &n.children {
                    if ch != 0 && sp < stack.len() {
                        stack[sp] = ch;
                        sp += 1;
                    }
                }
            }
        }
        (fx, fy)
    }
}

/// Spatial hash grid anti-overlap pass ($O(N)$ expected time) ensuring neither node glyphs nor
/// their author-year captions pile on top of each other.
fn resolve_overlaps_spatial_hash(
    bodies: &mut [Body],
    min_gap_x: f64,
    min_gap_y: f64,
    x_weight: f64,
    passes: usize,
) {
    if bodies.len() < 2 {
        return;
    }
    let max_r = bodies.iter().map(|b| b.r).fold(10.0_f64, f64::max);
    let cell_w = (max_r * 2.0 + min_gap_x).max(32.0);
    let cell_h = (max_r * 2.0 + min_gap_y).max(24.0);
    let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::with_capacity(bodies.len());

    for _ in 0..passes {
        grid.clear();
        for (i, b) in bodies.iter().enumerate() {
            let gx = (b.x / cell_w).floor() as i32;
            let gy = (b.y / cell_h).floor() as i32;
            grid.entry((gx, gy)).or_default().push(i);
        }

        let mut disp_x = vec![0.0_f64; bodies.len()];
        let mut disp_y = vec![0.0_f64; bodies.len()];

        for (&(gx, gy), bucket) in &grid {
            for dx_cell in -1..=1 {
                for dy_cell in -1..=1 {
                    let Some(other_bucket) = grid.get(&(gx + dx_cell, gy + dy_cell)) else {
                        continue;
                    };
                    for &i in bucket {
                        for &j in other_bucket {
                            if j <= i {
                                continue;
                            }
                            let a = bodies[i];
                            let b = bodies[j];
                            let rx = a.r + b.r + min_gap_x;
                            let ry = a.r + b.r + min_gap_y;
                            let mut dx = b.x - a.x;
                            let mut dy = b.y - a.y;
                            if dx.abs() < 1e-4 && dy.abs() < 1e-4 {
                                let golden_turn = 0.5 * (5.0_f64.sqrt() - 1.0);
                                let angle = ((i as f64 * golden_turn) % 1.0) * std::f64::consts::TAU;
                                dx = angle.cos() * 0.5;
                                dy = angle.sin() * 0.5;
                            }
                            // Elliptical clearance check matching wider horizontal labels
                            let nx = dx / rx;
                            let ny = dy / ry;
                            let ell_sq = nx * nx + ny * ny;
                            if ell_sq < 1.0 {
                                let ell = ell_sq.sqrt().max(1e-4);
                                let overlap = (1.0 - ell) * 0.42;
                                let px = (nx / ell) * rx * overlap * x_weight;
                                let py = (ny / ell) * ry * overlap;
                                disp_x[i] -= px;
                                disp_x[j] += px;
                                disp_y[i] -= py;
                                disp_y[j] += py;
                            }
                        }
                    }
                }
            }
        }

        for (i, b) in bodies.iter_mut().enumerate() {
            b.x += disp_x[i].clamp(-60.0, 60.0);
            b.y += disp_y[i].clamp(-60.0, 60.0);
        }
    }
}

fn connected_components(n: usize, edges: &[(usize, usize)]) -> Vec<Vec<usize>> {
    let mut adj = vec![Vec::<usize>::new(); n];
    for &(u, v) in edges {
        adj[u].push(v);
        adj[v].push(u);
    }
    let mut visited = vec![false; n];
    let mut comps: Vec<Vec<usize>> = Vec::new();
    let mut queue = VecDeque::new();
    for start in 0..n {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        queue.push_back(start);
        let mut comp = Vec::new();
        while let Some(u) = queue.pop_front() {
            comp.push(u);
            for &v in &adj[u] {
                if !visited[v] {
                    visited[v] = true;
                    queue.push_back(v);
                }
            }
        }
        comps.push(comp);
    }
    // Place largest connected components first (center of abstract layout)
    comps.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a[0].cmp(&b[0])));
    comps
}

/// Computes a scalable, deterministic $O(N \log N)$ citation graph layout off the UI thread.
///
/// - `Chronological`: places nodes along a horizontal year timeline with dynamic canvas scaling
///   and Barnes-Hut repulsion + spatial-hash de-clumping so large catalogs stay legible.
/// - `Abstract`: ignores publication year completely, packing connected components and running
///   Barnes-Hut force-directed expansion with generous caption clearance for an evenly spaced map.
pub fn compute_citation_graph_layout(
    nodes: &[GraphLayoutNodeInput],
    edges: &[GraphLayoutEdgeInput],
    mode: CitationGraphLayoutMode,
    spacing: f64,
) -> CitationGraphLayoutResult {
    if nodes.is_empty() {
        return CitationGraphLayoutResult {
            width: 960.0,
            height: 540.0,
            nodes: Vec::new(),
            year_ticks: Vec::new(),
        };
    }

    let sp = if spacing.is_finite() {
        spacing.clamp(0.75, 2.5)
    } else {
        1.25
    };
    let n = nodes.len();

    let mut id_to_idx: HashMap<i64, usize> = HashMap::with_capacity(n);
    for (i, node) in nodes.iter().enumerate() {
        id_to_idx.insert(node.document_id, i);
    }

    let mut edge_pairs: Vec<(usize, usize)> = Vec::with_capacity(edges.len());
    for e in edges {
        if let (Some(&u), Some(&v)) = (id_to_idx.get(&e.source_doc_id), id_to_idx.get(&e.target_doc_id)) {
            if u != v {
                edge_pairs.push((u, v));
            }
        }
    }

    match mode {
        CitationGraphLayoutMode::Chronological => {
            compute_chronological_layout(nodes, &edge_pairs, sp)
        }
        CitationGraphLayoutMode::Abstract => compute_abstract_layout(nodes, &edge_pairs, sp),
    }
}

fn node_radius(in_degree: usize) -> f64 {
    (8.0 + (in_degree as f64).sqrt() * 3.4).min(21.0)
}

fn compute_chronological_layout(
    nodes: &[GraphLayoutNodeInput],
    edges: &[(usize, usize)],
    sp: f64,
) -> CitationGraphLayoutResult {
    let n = nodes.len();
    let valid_years: Vec<i64> = nodes
        .iter()
        .filter_map(|node| node.year.filter(|&y| (1600..=2100).contains(&y)))
        .collect();
    let has_years = valid_years.len() >= 2;
    let min_y = valid_years.iter().copied().min().unwrap_or(2000);
    let max_y = valid_years.iter().copied().max().unwrap_or(2025);
    let span_y = (max_y - min_y).max(1) as f64;

    // Count densest single year column so catalogs with many recent papers get vertical breathing room
    let mut year_counts: HashMap<i64, usize> = HashMap::new();
    for &y in &valid_years {
        *year_counts.entry(y).or_insert(0) += 1;
    }
    let max_year_bucket = year_counts.values().copied().max().unwrap_or(1);

    let sqrt_n = (n as f64).sqrt();
    let w = ((980.0 + sqrt_n * 210.0 + (n as f64) * 3.6) * sp).clamp(960.0, 9600.0);
    let bucket_h = (max_year_bucket as f64) * 44.0 * sp + PAD_TOP + PAD_BOT + 80.0;
    let base_h = (560.0 + sqrt_n * 165.0 + (n as f64) * 2.4) * sp;
    let h = base_h.max(bucket_h.min(5400.0)).clamp(540.0, 6400.0);

    let usable_w = (w - PAD_X * 2.0).max(200.0);
    let usable_h = (h - PAD_TOP - PAD_BOT).max(200.0);

    // Deterministic initial coordinates
    let mut bodies: Vec<Body> = Vec::with_capacity(n);
    let mut target_x: Vec<f64> = Vec::with_capacity(n);
    let mut seen_in_year: HashMap<i64, usize> = HashMap::new();

    for (idx, node) in nodes.iter().enumerate() {
        let r = node_radius(node.in_degree);
        let deg = node.in_degree + node.out_degree;
        let mass = 1.0 + (deg as f64).sqrt() * 0.45;
        let (x, y) = if has_years {
            if let Some(y_val) = node.year.filter(|&y| (1600..=2100).contains(&y)) {
                let frac = (y_val - min_y) as f64 / span_y;
                let bx = PAD_X + frac * (usable_w * 0.92);
                let rank = *seen_in_year.entry(y_val).or_insert(0);
                *seen_in_year.get_mut(&y_val).unwrap() += 1;
                let total_in_y = year_counts.get(&y_val).copied().unwrap_or(1).max(1);
                let frac_y = (rank as f64 + 0.5) / (total_in_y as f64);
                // Slight deterministic horizontal zigzag in busy years helps Barnes-Hut fan out cleanly
                let jitter_x = if total_in_y > 3 {
                    (((rank % 3) as f64) - 1.0) * 18.0 * sp
                } else {
                    0.0
                };
                (bx + jitter_x, PAD_TOP + 24.0 + frac_y * (usable_h - 48.0))
            } else {
                let frac_y = ((idx as f64 * 0.6180339887) % 1.0 + 1.0) % 1.0;
                (PAD_X + usable_w * 0.97, PAD_TOP + 24.0 + frac_y * (usable_h - 48.0))
            }
        } else {
            let cols = ((n as f64 * 1.5).sqrt().ceil() as usize).max(2);
            let col = idx % cols;
            let row = idx / cols;
            let rows = n.div_ceil(cols).max(1);
            let bx = PAD_X + (col as f64 + 0.5) / (cols as f64) * usable_w;
            let by = PAD_TOP + (row as f64 + 0.5) / (rows as f64) * usable_h;
            (bx, by)
        };
        target_x.push(x);
        bodies.push(Body { x, y, r, mass });
    }

    let iterations = if n > 400 { 95 } else { 115 };
    let rep_strength = 4200.0 * sp * sp;
    let theta_sq = 0.72 * 0.72;
    let softening_sq = 320.0 * sp;

    for it in 0..iterations {
        let cooling = 1.0 - (it as f64 / iterations as f64) * 0.75;
        let max_step = (46.0 * sp) * cooling;
        let tree = BarnesHutTree::build(&bodies);

        let mut fx = vec![0.0_f64; n];
        let mut fy = vec![0.0_f64; n];

        for i in 0..n {
            let (rx, ry) = tree.accumulate_repulsion(
                i,
                bodies[i].x,
                bodies[i].y,
                rep_strength,
                theta_sq,
                softening_sq,
            );
            fx[i] += rx * if has_years { 0.34 } else { 0.85 };
            fy[i] += ry;
        }

        // Edge spring attraction (primarily vertical in chronological mode)
        for &(u, v) in edges {
            let dy = bodies[v].y - bodies[u].y;
            let pull_y = dy * 0.042;
            fy[u] += pull_y;
            fy[v] -= pull_y;
            if !has_years {
                let dx = bodies[v].x - bodies[u].x;
                let desired = 120.0 * sp;
                let dist = dx.abs() + 0.01;
                let pull_x = (dist - desired) * 0.018 * dx.signum();
                fx[u] += pull_x;
                fx[v] -= pull_x;
            }
        }

        // Year tether + center vertical gravity
        let mid_y = PAD_TOP + usable_h * 0.5;
        for i in 0..n {
            if has_years {
                fx[i] += (target_x[i] - bodies[i].x) * 0.16;
            }
            fy[i] += (mid_y - bodies[i].y) * 0.008;

            let mag = fx[i].hypot(fy[i]);
            if mag > max_step {
                let scale = max_step / mag;
                fx[i] *= scale;
                fy[i] *= scale;
            }
            bodies[i].x = (bodies[i].x + fx[i]).clamp(PAD_X - 24.0, w - PAD_X + 24.0);
            bodies[i].y = (bodies[i].y + fy[i]).clamp(PAD_TOP + 12.0, h - PAD_BOT - 18.0);
        }
    }

    // Final caption-aware anti-overlap pass
    resolve_overlaps_spatial_hash(
        &mut bodies,
        52.0 * sp,
        30.0 * sp,
        if has_years { 0.42 } else { 0.85 },
        10,
    );

    // Clamp cleanly inside canvas & expand bounds if needed so nothing clips
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y_pos = f64::INFINITY;
    let mut max_y_pos = f64::NEG_INFINITY;
    for b in &bodies {
        min_x = min_x.min(b.x - b.r);
        max_x = max_x.max(b.x + b.r);
        min_y_pos = min_y_pos.min(b.y - b.r);
        max_y_pos = max_y_pos.max(b.y + b.r + 18.0);
    }
    let shift_x = if min_x < PAD_X - 32.0 {
        (PAD_X - 32.0) - min_x
    } else {
        0.0
    };
    let shift_y = if min_y_pos < PAD_TOP {
        PAD_TOP - min_y_pos
    } else {
        0.0
    };
    for b in &mut bodies {
        b.x += shift_x;
        b.y += shift_y;
    }
    let final_w = w.max(max_x + shift_x + PAD_X);
    let final_h = h.max(max_y_pos + shift_y + PAD_BOT);

    let mut year_ticks = Vec::new();
    if has_years && max_y > min_y {
        let tick_count = ((max_y - min_y + 1) as usize).min(10);
        for i in 0..tick_count {
            let y_val = (min_y as f64
                + span_y * (i as f64) / ((tick_count.saturating_sub(1)).max(1) as f64))
                .round() as i64;
            if !year_ticks.iter().any(|t: &GraphLayoutYearTick| t.year == y_val) {
                let x = PAD_X + ((y_val - min_y) as f64 / span_y) * (usable_w * 0.92) + shift_x;
                year_ticks.push(GraphLayoutYearTick { year: y_val, x });
            }
        }
    }

    let out_nodes = nodes
        .iter()
        .enumerate()
        .map(|(i, node)| GraphLayoutNodePos {
            document_id: node.document_id,
            x: (bodies[i].x * 10.0).round() / 10.0,
            y: (bodies[i].y * 10.0).round() / 10.0,
            r: (bodies[i].r * 10.0).round() / 10.0,
        })
        .collect();

    CitationGraphLayoutResult {
        width: final_w.round(),
        height: final_h.round(),
        nodes: out_nodes,
        year_ticks,
    }
}

fn compute_abstract_layout(
    nodes: &[GraphLayoutNodeInput],
    edges: &[(usize, usize)],
    sp: f64,
) -> CitationGraphLayoutResult {
    let n = nodes.len();
    let comps = connected_components(n, edges);
    let golden_angle = std::f64::consts::PI * (3.0 - 5.0_f64.sqrt());
    let base_unit = 112.0 * sp;

    let mut bodies = vec![
        Body {
            x: 0.0,
            y: 0.0,
            r: 10.0,
            mass: 1.0,
        };
        n
    ];

    // Seed each connected component in an airy spiral ring so disconnected clusters start well-separated
    let mut cursor_angle = 0.0_f64;
    let mut ring_radius = 0.0_f64;

    for (c_idx, comp) in comps.iter().enumerate() {
        let comp_radius = if comp.len() == 1 {
            base_unit * 0.45
        } else {
            ((comp.len() as f64).sqrt() * base_unit * 0.62).max(base_unit * 0.7)
        };
        let (cx, cy) = if c_idx == 0 {
            ring_radius = comp_radius + base_unit * 1.1;
            (0.0, 0.0)
        } else {
            let arc_step = ((comp_radius * 2.3 + base_unit * 0.7) / ring_radius.max(base_unit))
                .clamp(0.25, 1.35);
            cursor_angle += arc_step;
            if cursor_angle > std::f64::consts::TAU {
                cursor_angle -= std::f64::consts::TAU;
                ring_radius += comp_radius * 2.0 + base_unit * 1.15;
            }
            (ring_radius * cursor_angle.cos(), ring_radius * cursor_angle.sin())
        };

        for (local_i, &idx) in comp.iter().enumerate() {
            let r = node_radius(nodes[idx].in_degree);
            let deg = nodes[idx].in_degree + nodes[idx].out_degree;
            let mass = 1.0 + (deg as f64).sqrt() * 0.5;
            let local_r = if comp.len() == 1 {
                0.0
            } else {
                ((local_i as f64 + 0.5).sqrt() / (comp.len() as f64).sqrt()) * comp_radius
            };
            let theta = (local_i as f64) * golden_angle;
            bodies[idx] = Body {
                x: cx + local_r * theta.cos(),
                y: cy + local_r * theta.sin(),
                r,
                mass,
            };
        }
    }

    // Barnes-Hut Fruchterman-Reingold force-directed simulation (pure abstract, zero year constraints)
    let ideal_len = 138.0 * sp;
    let rep_strength = ideal_len * ideal_len * 0.95;
    let iterations = if n > 450 { 110 } else { 145 };
    let theta_sq = 0.72 * 0.72;
    let softening_sq = (ideal_len * 0.25).powi(2);

    // Precompute connected flags so isolated nodes experience gentle radial gravity instead of drifting to infinity
    let mut has_edge = vec![false; n];
    for &(u, v) in edges {
        has_edge[u] = true;
        has_edge[v] = true;
    }

    for it in 0..iterations {
        let cooling = 1.0 - (it as f64 / iterations as f64) * 0.84;
        let max_step = (72.0 * sp) * cooling;
        let tree = BarnesHutTree::build(&bodies);

        let mut fx = vec![0.0_f64; n];
        let mut fy = vec![0.0_f64; n];

        for i in 0..n {
            let (rx, ry) = tree.accumulate_repulsion(
                i,
                bodies[i].x,
                bodies[i].y,
                rep_strength,
                theta_sq,
                softening_sq,
            );
            fx[i] += rx;
            fy[i] += ry;
        }

        // Spring attraction along citation edges
        for &(u, v) in edges {
            let dx = bodies[v].x - bodies[u].x;
            let dy = bodies[v].y - bodies[u].y;
            let dist = dx.hypot(dy).max(1.0);
            // Smooth Hookean-LinLog hybrid pulls connected clusters together without collapsing hubs
            let force = ((dist - ideal_len) / ideal_len) * (dist.ln().max(1.0)) * 5.2;
            let ax = (dx / dist) * force;
            let ay = (dy / dist) * force;
            fx[u] += ax;
            fy[u] += ay;
            fx[v] -= ax;
            fy[v] -= ay;
        }

        // Gentle central gravity keeps disconnected components orbiting cleanly together
        for i in 0..n {
            let grav = if has_edge[i] { 0.014 } else { 0.024 };
            fx[i] -= bodies[i].x * grav;
            fy[i] -= bodies[i].y * grav;

            let mag = fx[i].hypot(fy[i]);
            if mag > max_step {
                let s = max_step / mag;
                fx[i] *= s;
                fy[i] *= s;
            }
            bodies[i].x += fx[i];
            bodies[i].y += fy[i];
        }
    }

    // Generous caption-aware overlap elimination (wide horizontal margin for author+year labels)
    resolve_overlaps_spatial_hash(&mut bodies, 78.0 * sp, 44.0 * sp, 1.0, 14);

    // Normalize bounding box cleanly into positive SVG coordinates with comfortable margins
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for b in &bodies {
        min_x = min_x.min(b.x - b.r - 48.0);
        max_x = max_x.max(b.x + b.r + 48.0);
        min_y = min_y.min(b.y - b.r - 16.0);
        max_y = max_y.max(b.y + b.r + 28.0);
    }

    let content_w = (max_x - min_x).max(400.0);
    let content_h = (max_y - min_y).max(300.0);
    let final_w = (content_w + PAD_X * 1.4).max(960.0);
    let final_h = (content_h + PAD_TOP + PAD_BOT).max(540.0);

    let offset_x = (final_w - content_w) * 0.5 - min_x;
    let offset_y = (final_h - content_h) * 0.5 - min_y;

    let out_nodes = nodes
        .iter()
        .enumerate()
        .map(|(i, node)| GraphLayoutNodePos {
            document_id: node.document_id,
            x: ((bodies[i].x + offset_x) * 10.0).round() / 10.0,
            y: ((bodies[i].y + offset_y) * 10.0).round() / 10.0,
            r: (bodies[i].r * 10.0).round() / 10.0,
        })
        .collect();

    CitationGraphLayoutResult {
        width: final_w.round(),
        height: final_h.round(),
        nodes: out_nodes,
        year_ticks: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abstract_and_chronological_layouts_scale_to_500_nodes_without_nan_or_collapse() {
        let nodes: Vec<GraphLayoutNodeInput> = (1..=500i64)
            .map(|id| GraphLayoutNodeInput {
                document_id: id,
                year: Some(1980 + (id % 45)),
                in_degree: (id % 7) as usize,
                out_degree: ((id + 2) % 5) as usize,
            })
            .collect();
        let edges: Vec<GraphLayoutEdgeInput> = (2..=500i64)
            .filter(|id| id % 2 == 0)
            .map(|id| GraphLayoutEdgeInput {
                source_doc_id: id,
                target_doc_id: (id / 2).max(1),
            })
            .collect();

        let chrono = compute_citation_graph_layout(
            &nodes,
            &edges,
            CitationGraphLayoutMode::Chronological,
            1.4,
        );
        assert_eq!(chrono.nodes.len(), 500);
        assert!(chrono.width > 2000.0, "large catalog canvas must expand beyond legacy 2000px cap");
        assert!(!chrono.year_ticks.is_empty());
        assert!(chrono
            .nodes
            .iter()
            .all(|p| p.x.is_finite() && p.y.is_finite() && p.r > 0.0));

        let abs = compute_citation_graph_layout(
            &nodes,
            &edges,
            CitationGraphLayoutMode::Abstract,
            1.5,
        );
        assert_eq!(abs.nodes.len(), 500);
        assert!(abs.year_ticks.is_empty());
        assert!(abs
            .nodes
            .iter()
            .all(|p| p.x.is_finite() && p.y.is_finite() && p.x >= 0.0 && p.y >= 0.0));

        // Verify nodes are genuinely spaced out rather than clumped into a tight blob
        let mut min_dist = f64::INFINITY;
        for i in 0..80 {
            for j in (i + 1)..80 {
                let d = (abs.nodes[i].x - abs.nodes[j].x).hypot(abs.nodes[i].y - abs.nodes[j].y);
                if d < min_dist {
                    min_dist = d;
                }
            }
        }
        assert!(
            min_dist > 16.0,
            "abstract spaced layout should separate nodes cleanly (min_dist={min_dist})"
        );
    }
}
