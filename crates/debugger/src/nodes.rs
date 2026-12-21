//! Node views for `engine:tree`, `engine:props` and `engine:find`.
//!
//! These read the node map, which is why they answer on whatever thread the request
//! arrived on instead of the render thread.

use std::collections::HashMap;

use moyu_core::base::{Bound, MoyuCursor, Point};
use moyu_core::core::{Core, NodeLock, try_get_core};
use moyu_core::nodes::NodeBase;
use moyu_core::traits::{FocusablePayload, Node};
use moyu_core::utils::hit_test::{get_local_logical_position, hit_test};
use serde::Serialize;

/// Optional per-node groups a listing can ask for.
///
/// A request names the groups it wants; anything it does not name stays absent, which
/// keeps a response the same size it has always been when no group is asked for.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Include(u8);

impl Include {
    pub(super) const CONTENT: Self = Self(1 << 0);
    pub(super) const STATE: Self = Self(1 << 1);
    pub(super) const GEOMETRY: Self = Self(1 << 2);
    pub(super) const PATH: Self = Self(1 << 3);

    /// Read the group names a request asked for.
    ///
    /// Unknown names are ignored: a client may ask for groups an older engine does not
    /// have, and simply not receive them.
    pub(super) fn parse(names: &[String]) -> Self {
        let mut bits = 0;

        for name in names {
            bits |= match name.as_str() {
                "content" => Self::CONTENT.0,
                "state" => Self::STATE.0,
                "geometry" => Self::GEOMETRY.0,
                "path" => Self::PATH.0,
                _ => 0,
            };
        }

        Self(bits)
    }

    pub(super) fn has(self, group: Self) -> bool {
        self.0 & group.0 != 0
    }
}

/// The optional fields a listing can add to a node.
///
/// Both a tree node and a `find` match carry these; which fields are filled depends on
/// the groups the request asked for.
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Extras {
    /* `content` group */
    /// [`Node::debug_content`], or a summary of the recorded properties.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,

    /* `state` group */
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effective: Option<Effective>,
    /// Whether the node's own flags and geometry allow it to be hit at all.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hittable: Option<bool>,
    /// The node that turned `effective.visible` off: the nearest invisible one, which
    /// is the node itself when its own flag is off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hidden_by: Option<u32>,
    /// The same, for `effective.interactive`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interactive_by: Option<u32>,
    /// The cursor the node resolves to, its own or the nearest ancestor's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,

    /* `geometry` group */
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<Size>,
    /// The node's bounds in stage coordinates, as of the last rendered frame.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage_bounds: Option<Bounds>,
    /// Position among siblings in paint order; absent for the root.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paint_index: Option<usize>,

    /* `path` group */
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<u32>,
    /// Child-index chain from the root, such as `0/3/1`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// One node in a tree listing.
///
/// Children are listed without their own children unless a depth asks for more, so a
/// client that only needs the next level reads it by asking for a child's id instead
/// of receiving the whole subtree.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeSummary {
    pub id: u32,
    /// [`Node::node_type`].
    #[serde(rename = "type")]
    pub node_type: &'static str,
    pub label: String,
    /// The node's own flag; [`Effective::visible`] says whether it is actually drawn.
    pub visible: bool,
    pub children: Vec<NodeSummary>,
    #[serde(flatten)]
    pub extras: Extras,
}

/// One match of a `find` query: a tree node without its children.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeMatch {
    pub id: u32,
    #[serde(rename = "type")]
    pub node_type: &'static str,
    pub label: String,
    pub visible: bool,
    #[serde(flatten)]
    pub extras: Extras,
}

/// What rendering and hit testing make of a node's own flags.
#[derive(Serialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub struct Effective {
    pub visible: bool,
    /// Opacity multiplied with every ancestor's.
    pub opacity: f32,
    pub interactive: bool,
}

/// A node together with the properties it received and the values the engine derived.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeDetails {
    pub id: u32,
    #[serde(rename = "type")]
    pub node_type: &'static str,
    /// Last property object received from JS; absent when none was recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub props: Option<serde_json::Value>,
    /// [`Node::debug_content`], or a summary taken from the recorded properties when
    /// the node type does not describe itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// [`Node::debug_state`], for node types that report their own facts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<serde_json::Value>,
    pub derived: Derived,
}

/// Values the engine computed for a node, as opposed to the ones JS passed in.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Derived {
    pub visible: bool,
    pub opacity: f32,
    pub global_opacity: f32,
    pub interactive: bool,
    pub z_index: i32,
    pub position: Vector2,
    pub scale: Vector2,
    pub rotation: f32,
    pub skew: Vector2,
    pub size: Size,
    pub intrinsic_size: Size,
    /// Bounds relative to the node itself.
    pub bounds: Bounds,
    /// The same bounds in stage coordinates, as of the last rendered frame.
    pub stage_bounds: Bounds,

    pub effective: Effective,
    pub hittable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hidden_by: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interactive_by: Option<u32>,
    pub cursor: String,
    pub hit_test_self: bool,
    pub exclude_from_layout: bool,
    pub layout_position: Vector2,
    pub anchor: Vector2,
    pub pivot: Vector2,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paint_index: Option<usize>,
}

#[derive(Serialize)]
pub struct Vector2 {
    pub x: f32,
    pub y: f32,
}

#[derive(Serialize)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

#[derive(Serialize)]
pub struct Bounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Ancestor flags folded into the values a node actually renders and hits with.
#[derive(Clone, Copy)]
pub(super) struct Inherited {
    visible: bool,
    interactive: bool,
    hidden_by: Option<u32>,
    interactive_by: Option<u32>,
    cursor: MoyuCursor,
}

impl Inherited {
    /// The state a walk starts from, before the first node.
    pub(super) fn root() -> Self {
        Self {
            visible: true,
            interactive: true,
            hidden_by: None,
            interactive_by: None,
            cursor: MoyuCursor::default(),
        }
    }

    /// Fold one node's own flags in. The result describes that node, not its children.
    pub(super) fn descend(&self, node: &dyn Node) -> Self {
        let base = node.base();
        let id = *base.id();

        Self {
            visible: self.visible && base.visible(),
            hidden_by: if base.visible() {
                self.hidden_by
            } else {
                Some(id)
            },
            interactive: self.interactive && base.interactive(),
            interactive_by: if base.interactive() {
                self.interactive_by
            } else {
                Some(id)
            },
            cursor: base.cursor().unwrap_or(self.cursor),
        }
    }

    pub(super) fn visible(&self) -> bool {
        self.visible
    }

    pub(super) fn interactive(&self) -> bool {
        self.interactive
    }
}

/// Where a node sits in the tree, for the fields a walk cannot inherit.
#[derive(Default)]
pub(super) struct Location {
    pub parent_id: Option<u32>,
    pub paint_index: Option<usize>,
    pub path: Option<String>,
}

/// Describe a node together with `depth` levels of its children.
pub(super) fn tree(
    node: &dyn Node,
    depth: u32,
    include: Include,
    inherited: &Inherited,
    location: Location,
) -> NodeSummary {
    let base = node.base();
    let id = *base.id();
    let flags = inherited.descend(node);

    let mut summary = NodeSummary {
        id,
        node_type: node.node_type(),
        label: base.label().clone(),
        visible: base.visible(),
        children: Vec::new(),
        extras: extras(node, include, &flags, &location),
    };

    if depth > 0 {
        let paint_order = include.has(Include::GEOMETRY).then(|| paint_indices(base));

        summary.children = base
            .children()
            .iter()
            .enumerate()
            .map(|(index, child)| {
                let child = child.read();
                let child_id = *child.base().id();

                tree(
                    child.as_ref(),
                    depth - 1,
                    include,
                    &flags,
                    Location {
                        parent_id: Some(id),
                        paint_index: paint_order
                            .as_ref()
                            .and_then(|order| order.get(&child_id).copied()),
                        path: location
                            .path
                            .as_ref()
                            .map(|parent| format!("{parent}/{index}")),
                    },
                )
            })
            .collect();
    }

    summary
}

/// Fill the optional fields a request asked for.
fn extras(node: &dyn Node, include: Include, flags: &Inherited, location: &Location) -> Extras {
    let base = node.base();
    let mut extras = Extras::default();

    if include.has(Include::CONTENT) {
        extras.content = node
            .debug_content()
            .or_else(|| crate::props::summary(*base.id()));
    }

    if include.has(Include::STATE) {
        extras.effective = Some(effective(node, flags));
        extras.hittable = Some(hittable(node, flags));
        extras.hidden_by = flags.hidden_by;
        extras.interactive_by = flags.interactive_by;
        extras.cursor = Some(flags.cursor.name().to_string());
    }

    if include.has(Include::GEOMETRY) {
        extras.size = Some(size(base.layout_size()));
        extras.stage_bounds = Some(bounds(base.global_content_bounds()));
        extras.paint_index = location.paint_index;
    }

    if include.has(Include::PATH) {
        extras.parent_id = location.parent_id;
        extras.path = location.path.clone();
    }

    extras
}

/// Describe a node's properties and derived state.
pub(super) fn details(node: &dyn Node, props: Option<serde_json::Value>) -> NodeDetails {
    let base = node.base();
    let id = *base.id();
    let flags = inherited_of(id).descend(node);
    let location = locate(id);

    NodeDetails {
        id,
        node_type: node.node_type(),
        content: node.debug_content().or_else(|| crate::props::summary(id)),
        state: node.debug_state(),
        props,
        derived: Derived {
            visible: base.visible(),
            opacity: *base.opacity(),
            global_opacity: *base.global_opacity(),
            interactive: base.interactive(),
            z_index: base.z_index(),
            position: vector(base.translate()),
            scale: vector(base.scale()),
            rotation: *base.rotation(),
            skew: vector(base.skew()),
            size: size(base.layout_size()),
            intrinsic_size: size(base.intrinsic_size()),
            bounds: bounds(base.content_bounds()),
            stage_bounds: bounds(base.global_content_bounds()),
            effective: effective(node, &flags),
            hittable: hittable(node, &flags),
            hidden_by: flags.hidden_by,
            interactive_by: flags.interactive_by,
            cursor: flags.cursor.name().to_string(),
            hit_test_self: base.hit_test_self(),
            exclude_from_layout: base.exclude_from_layout(),
            layout_position: vector(base.layout_position()),
            anchor: vector(base.anchor()),
            pivot: vector(base.pivot()),
            paint_index: location.paint_index,
        },
    }
}

/// The effective values of a node whose ancestors have already been folded in.
pub(super) fn effective(node: &dyn Node, flags: &Inherited) -> Effective {
    Effective {
        visible: flags.visible(),
        opacity: *node.base().global_opacity(),
        interactive: flags.interactive(),
    }
}

/// Whether a node's own flags and geometry allow it to be hit at all.
///
/// This is a deduction, not a promise: a sibling painted above the node can still take
/// the hit, and the engine does not know which nodes have event listeners.
pub(super) fn hittable(node: &dyn Node, flags: &Inherited) -> bool {
    let base = node.base();

    flags.visible()
        && flags.interactive()
        && base.hit_test_self()
        && !base.global_content_bounds().is_empty()
}

/// Fold the flags of a node's ancestors, excluding the node itself.
///
/// The node under inspection is already read-locked by the caller, so it must not be
/// locked again here.
pub(super) fn inherited_of(node_id: u32) -> Inherited {
    let mut inherited = Inherited::root();

    for ancestor in ancestors_of(node_id) {
        inherited = inherited.descend(ancestor.read().as_ref());
    }

    inherited
}

/// Strict ancestors of a node, root first.
///
/// The node map has no parent pointers, so this is one depth-first search.
fn ancestors_of(node_id: u32) -> Vec<NodeLock> {
    fn walk(node: &dyn Node, target: u32, chain: &mut Vec<NodeLock>) -> bool {
        for child in node.base().children() {
            if *child.read().base().id() == target {
                return true;
            }

            chain.push(child.clone());

            if walk(child.read().as_ref(), target, chain) {
                return true;
            }

            chain.pop();
        }

        false
    }

    let Some(root) = find(0) else {
        return Vec::new();
    };

    let mut chain = Vec::new();

    if node_id != 0 {
        walk(root.read().as_ref(), node_id, &mut chain);
    }

    chain
}

/// Resolve the parent, paint index and path of a node.
pub(super) fn locate(node_id: u32) -> Location {
    if node_id == 0 {
        return Location {
            parent_id: None,
            paint_index: None,
            path: Some("0".to_string()),
        };
    }

    let Some(root) = find(0) else {
        return Location::default();
    };

    let mut steps = Vec::new();

    if !path_steps(root.read().as_ref(), node_id, &mut steps) {
        return Location::default();
    }

    let parent_id = Some(match steps.len() {
        0 | 1 => 0,
        len => steps[len - 2].0,
    });
    let path = std::iter::once("0".to_string())
        .chain(steps.iter().map(|(_, index)| index.to_string()))
        .collect::<Vec<_>>()
        .join("/");
    let paint_index = parent_id.and_then(|parent_id| {
        let parent = find(parent_id)?;
        let parent = parent.read();

        paint_indices(parent.base()).get(&node_id).copied()
    });

    Location {
        parent_id,
        paint_index,
        path: Some(path),
    }
}

/// Collect the node id and child index of every step from the root down to `target`.
fn path_steps(node: &dyn Node, target: u32, steps: &mut Vec<(u32, usize)>) -> bool {
    for (index, child) in node.base().children().iter().enumerate() {
        let child_id = *child.read().base().id();

        steps.push((child_id, index));

        if child_id == target || path_steps(child.read().as_ref(), target, steps) {
            return true;
        }

        steps.pop();
    }

    false
}

/// Position of every child in paint order, keyed by node id.
fn paint_indices(base: &NodeBase) -> HashMap<u32, usize> {
    base.children_in_paint_order()
        .iter()
        .enumerate()
        .map(|(index, child)| (*child.read().base().id(), index))
        .collect()
}

/// Conditions a `find` query matches nodes against.
pub(super) struct FindQuery {
    pub node_type: Option<String>,
    pub label_contains: Option<String>,
    pub content_contains: Option<String>,
    pub visible: Option<bool>,
    pub hittable: Option<bool>,
    /// Stage rectangle that a node's bounds must intersect.
    pub stage_bounds: Option<(f32, f32, f32, f32)>,
    pub include: Include,
    pub limit: usize,
}

/// What a `find` query reached.
pub(super) struct FindResult {
    /// Whether the walk stopped because `limit` was reached.
    pub truncated: bool,
    pub nodes: Vec<NodeMatch>,
}

/// Collect the nodes that match `query`, in depth-first paint order.
///
/// The walk stops as soon as `limit` matches are collected, so no total is reported:
/// matching on content text builds a summary string per candidate node, and a full scan
/// to count would cost more than the answer is worth.
pub(super) fn find_nodes(query: &FindQuery) -> FindResult {
    let mut nodes = Vec::new();

    let truncated = match find(0) {
        Some(root) => collect_matches(
            root.read().as_ref(),
            query,
            &Inherited::root(),
            Location {
                parent_id: None,
                paint_index: None,
                path: query.include.has(Include::PATH).then(|| "0".to_string()),
            },
            &mut nodes,
        ),
        None => false,
    };

    FindResult { truncated, nodes }
}

/// Walk one node and its subtree, returning whether the limit stopped the walk.
fn collect_matches(
    node: &dyn Node,
    query: &FindQuery,
    inherited: &Inherited,
    location: Location,
    out: &mut Vec<NodeMatch>,
) -> bool {
    let base = node.base();
    let flags = inherited.descend(node);

    if matches(node, query, &flags) {
        out.push(NodeMatch {
            id: *base.id(),
            node_type: node.node_type(),
            label: base.label().clone(),
            visible: base.visible(),
            extras: extras(node, query.include, &flags, &location),
        });

        if out.len() >= query.limit {
            return true;
        }
    }

    let paint_order = query
        .include
        .has(Include::GEOMETRY)
        .then(|| paint_indices(base));

    for (index, child) in base.children().iter().enumerate() {
        let child = child.read();
        let child_id = *child.base().id();

        if collect_matches(
            child.as_ref(),
            query,
            &flags,
            Location {
                parent_id: Some(*base.id()),
                paint_index: paint_order
                    .as_ref()
                    .and_then(|order| order.get(&child_id).copied()),
                path: location
                    .path
                    .as_ref()
                    .map(|parent| format!("{parent}/{index}")),
            },
            out,
        ) {
            return true;
        }
    }

    false
}

/// Whether a node satisfies every condition in `query`.
fn matches(node: &dyn Node, query: &FindQuery, flags: &Inherited) -> bool {
    let base = node.base();

    if let Some(node_type) = &query.node_type
        && node.node_type() != node_type
    {
        return false;
    }

    if let Some(label) = &query.label_contains
        && !base.label().contains(label.as_str())
    {
        return false;
    }

    if let Some(content) = &query.content_contains {
        let text = node
            .debug_content()
            .or_else(|| crate::props::summary(*base.id()))
            .unwrap_or_default();

        if !text.contains(content.as_str()) {
            return false;
        }
    }

    if let Some(expected) = query.visible
        && flags.visible() != expected
    {
        return false;
    }

    if let Some(expected) = query.hittable
        && hittable(node, flags) != expected
    {
        return false;
    }

    if let Some((x, y, width, height)) = query.stage_bounds
        && !intersects(base.global_content_bounds(), x, y, width, height)
    {
        return false;
    }

    true
}

fn intersects(bound: &Bound, x: f32, y: f32, width: f32, height: f32) -> bool {
    bound.min_x() < x + width
        && x < bound.max_x()
        && bound.min_y() < y + height
        && y < bound.max_y()
}

/// What input at a stage point would reach.
pub(super) struct HitTestReport {
    pub point: (f32, f32),
    pub target_node_id: u32,
    pub bubble_node_ids: Vec<u32>,
    pub local_point: (f32, f32),
    pub cursor: String,
    /// Whether a requested node has no bounds, so it can never be hit.
    pub empty_bounds: Option<bool>,
    /// Set when the probe did not land on the requested node.
    pub covered_by: Option<u32>,
}

/// Probe a stage point without changing any input state.
///
/// Runs on the engine thread, next to input handling and rendering, so the answer
/// describes the same state a real click would see. Nothing is dispatched.
pub(super) fn hit_test_at(core: &Core, x: f32, y: f32, requested: Option<u32>) -> HitTestReport {
    let payload = FocusablePayload {
        surface_size: core.surface_size(),
        stage_size: core.stage_size(),
    };
    let target = hit_test(&core.root_node(), x, y, &payload);

    let (target_node_id, bubble_node_ids, local_point, cursor) = match target {
        Some(target) => {
            let node = target.node.read();
            let (local_x, local_y) = get_local_logical_position(node.as_ref(), x, y);

            (
                *node.base().id(),
                target.parent_ids.clone(),
                (local_x, local_y),
                target.cursor.name().to_string(),
            )
        }
        None => (
            0,
            Vec::new(),
            (x, y),
            MoyuCursor::default().name().to_string(),
        ),
    };

    let empty_bounds = requested.map(|node_id| {
        find(node_id).is_none_or(|node| node.read().base().global_content_bounds().is_empty())
    });
    // A node without bounds can never be hit, so it is not "covered" by anything.
    let covered_by = match empty_bounds {
        Some(true) => None,
        _ => requested.filter(|node_id| *node_id != target_node_id),
    };

    HitTestReport {
        point: (x, y),
        target_node_id,
        bubble_node_ids,
        local_point,
        cursor,
        empty_bounds,
        covered_by,
    }
}

/// Find a node in the map. Returns `None` for an id that is not there, which happens
/// when a client reads a node that has just been destroyed.
pub(super) fn find(node_id: u32) -> Option<NodeLock> {
    try_get_core()?
        .node_map()
        .get(&node_id)
        .map(|node| node.clone())
}

/// The stage rectangle of a node, as `(x, y, width, height)`.
///
/// `None` for a node that does not exist or has no bounds yet, which is what a node
/// looks like before its first frame.
pub(super) fn stage_rect_of(node_id: u32) -> Option<(f32, f32, f32, f32)> {
    let node = find(node_id)?;
    let node = node.read();
    let bounds = node.base().global_content_bounds();

    (!bounds.is_empty()).then(|| {
        (
            bounds.min_x(),
            bounds.min_y(),
            bounds.width(),
            bounds.height(),
        )
    })
}

/// Point in stage coordinates at the center of a node, used to target synthetic input.
///
/// Bounds are computed while rendering, so a node without visible content has none;
/// such a node falls back to its own origin, mapped into stage space.
pub(super) fn center_of(node_id: u32) -> Result<(f32, f32), String> {
    let node = find(node_id).ok_or_else(|| format!("No node with id {node_id}"))?;
    let node = node.read();
    let base = node.base();
    let bounds = base.global_content_bounds();

    if bounds.is_empty() {
        return Ok(base.global_transform().transform_point(0.0, 0.0));
    }

    Ok((
        bounds.min_x() + bounds.width() / 2.0,
        bounds.min_y() + bounds.height() / 2.0,
    ))
}

fn vector(point: &Point) -> Vector2 {
    Vector2 {
        x: point.x,
        y: point.y,
    }
}

fn size((width, height): (f32, f32)) -> Size {
    Size { width, height }
}

fn bounds(bound: &Bound) -> Bounds {
    Bounds {
        x: bound.min_x(),
        y: bound.min_y(),
        width: bound.width(),
        height: bound.height(),
    }
}
