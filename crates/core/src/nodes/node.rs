use std::sync::Arc;

use csscolorparser::Color;
use log::warn;
use ts_rs::TS;

use crate::apply_patch;
use crate::base::*;
use crate::core::NodeLock;
use crate::events::NodeEvent;
use crate::utils::convert::{JSValue, from_js};
use crate::utils::dispatch_event::dispatch_event;
use crate::utils::patch::Patch;

pub static mut NODE_ID: u32 = 0;

#[derive(Debug, Default)]
pub struct NodeBase {
    /// Debug label
    label: String,
    /// id
    id: u32,
    /// Natural width produced by node content or renderer preparation.
    intrinsic_width: f32,
    /// Natural height produced by node content or renderer preparation.
    intrinsic_height: f32,
    /// Final width used by layout, transforms, and rendering.
    layout_width: f32,
    /// Final height used by layout, transforms, and rendering.
    layout_height: f32,
    /// anchor point
    anchor: Point,
    /// pivot point
    pivot: Point,
    /// translate relative to parent
    translate: Point,
    /// Position assigned by a parent layout container.
    layout_position: Point,
    /// Whether the parent controls this node's untransformed layout position.
    parent_controls_layout: bool,
    /// Whether this node is excluded from its parent's measurement and arrangement.
    exclude_from_layout: bool,
    /// scale relative to parent
    scale: Point,
    /// rotation relative to parent
    rotation: f32,
    /// skew relative to parent
    skew: Point,
    /// visible to render
    visible: bool,
    /// tint color
    tint: Color,
    /// opcaity, aka alpha. Ranges from 0.0 to 1.0.
    opacity: f32,
    /// opacity that has been multiplied with parent
    global_opacity: f32,
    /// if this node will response to user input, will affect itself and all children
    interactive: bool,
    /// if this node itself can be a hit test target, children are unaffected
    hit_test_self: bool,
    /// cursor style, or `None` to inherit the one from the closest ancestor that sets
    /// it. Resolved during hit testing, not stored as a separate painted value the way
    /// `global_opacity` is, because only the node under the pointer ever needs it.
    cursor: Option<MoyuCursor>,
    /// Paint order among direct siblings.
    z_index: i32,
    /// AABB bounds of the node, relative to itself
    content_bounds: Bound,
    /// AABB bounds of the node, relative to global(stage)
    global_content_bounds: Bound,
    /// for update transform dirty check
    _update_id: u32,
    _current_update_id: u32,
    _need_prepare: bool,
    _need_update_vertices: bool,
    /// transform matrix relative to parent
    transform: Transform,
    /// transform matrix relative to global
    global_transform: Transform,
    /// children
    children: Vec<NodeLock>,
}

impl NodeBase {
    pub fn new(label: String) -> Self {
        let id = unsafe {
            let id = NODE_ID;
            NODE_ID += 1;
            id
        };
        Self {
            label,
            id,
            intrinsic_width: 0.0,
            intrinsic_height: 0.0,
            layout_width: 0.0,
            layout_height: 0.0,
            anchor: Point::default(),
            pivot: Point::default(),
            translate: Point::default(),
            layout_position: Point::default(),
            parent_controls_layout: false,
            exclude_from_layout: false,
            scale: Point::one(),
            rotation: 0.,
            skew: Point::default(),
            visible: true,
            tint: Color::new(1.0, 1.0, 1.0, 1.0),
            opacity: 1.0,
            global_opacity: 1.0,
            interactive: true,
            hit_test_self: true,
            cursor: None,
            z_index: 0,
            content_bounds: Bound::default(),
            global_content_bounds: Bound::default(),

            _update_id: 0,
            _current_update_id: 0,
            _need_prepare: true,
            _need_update_vertices: true,

            transform: Transform::default(),
            global_transform: Transform::default(),
            children: vec![],
        }
    }
}

impl NodeBase {
    pub fn node_type(&self) -> &'static str {
        unreachable!("Should not call Node::node_type, use NodeType::node_type(&node) instead.");
    }

    #[inline]
    pub fn pend_update(&mut self) {
        self._update_id += 1;
    }

    #[inline]
    pub fn pend_prepare(&mut self) {
        self._need_prepare = true;
        self.pend_update();
    }

    #[inline]
    pub fn cancel_update(&mut self) {
        self._update_id = self._current_update_id;
    }

    /// pop vertices update flag, returns the current flag value, and set it to false
    #[inline]
    pub fn pop_update_vertices(&mut self) -> bool {
        let flag = self._need_update_vertices;
        self._need_update_vertices = false;
        flag
    }

    #[inline]
    pub fn take_prepare(&mut self) -> bool {
        let flag = self._need_prepare;
        self._need_prepare = false;
        flag
    }

    #[inline]
    pub fn mark_update_vertices(&mut self) {
        self._need_update_vertices = true;
    }

    #[inline]
    pub fn needs_update_vertices(&self) -> bool {
        self._need_update_vertices
    }

    #[inline]
    pub fn id(&self) -> &u32 {
        &self.id
    }

    #[inline]
    pub fn label(&self) -> &String {
        &self.label
    }

    #[inline]
    pub fn update_id(&self) -> u32 {
        self._update_id
    }

    #[inline]
    pub fn width(&self) -> &f32 {
        &self.layout_width
    }
    #[inline]
    pub fn height(&self) -> &f32 {
        &self.layout_height
    }
    #[inline]
    pub fn intrinsic_size(&self) -> (f32, f32) {
        (self.intrinsic_width, self.intrinsic_height)
    }
    #[inline]
    pub fn layout_size(&self) -> (f32, f32) {
        (self.layout_width, self.layout_height)
    }
    #[inline]
    pub fn anchor(&self) -> &Point {
        &self.anchor
    }
    #[inline]
    pub fn pivot(&self) -> &Point {
        &self.pivot
    }
    #[inline]
    pub fn translate(&self) -> &Point {
        &self.translate
    }
    #[inline]
    pub fn layout_position(&self) -> &Point {
        &self.layout_position
    }
    #[inline]
    pub fn parent_controls_layout(&self) -> bool {
        self.parent_controls_layout
    }
    #[inline]
    pub fn exclude_from_layout(&self) -> bool {
        self.exclude_from_layout
    }
    #[inline]
    pub fn scale(&self) -> &Point {
        &self.scale
    }
    #[inline]
    pub fn rotation(&self) -> &f32 {
        &self.rotation
    }
    #[inline]
    pub fn skew(&self) -> &Point {
        &self.skew
    }
    #[inline]
    pub fn visible(&self) -> bool {
        self.visible
    }
    #[inline]
    pub fn tint(&self) -> &Color {
        &self.tint
    }
    #[inline]
    pub fn opacity(&self) -> &f32 {
        &self.opacity
    }
    #[inline]
    pub fn global_opacity(&self) -> &f32 {
        &self.global_opacity
    }
    #[inline]
    pub fn interactive(&self) -> bool {
        self.interactive
    }
    #[inline]
    pub fn hit_test_self(&self) -> bool {
        self.hit_test_self
    }
    #[inline]
    pub fn cursor(&self) -> Option<MoyuCursor> {
        self.cursor
    }
    #[inline]
    pub fn z_index(&self) -> i32 {
        self.z_index
    }

    #[inline]
    pub fn content_bounds(&self) -> &Bound {
        &self.content_bounds
    }

    #[inline]
    pub fn global_content_bounds(&self) -> &Bound {
        &self.global_content_bounds
    }

    #[inline]
    pub fn set_intrinsic_size(&mut self, width: f32, height: f32) {
        if self.intrinsic_width == width && self.intrinsic_height == height {
            return;
        }
        self.intrinsic_width = width;
        self.intrinsic_height = height;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_intrinsic_width(&mut self, width: f32) {
        if self.intrinsic_width == width {
            return;
        }
        self.intrinsic_width = width;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_intrinsic_height(&mut self, height: f32) {
        if self.intrinsic_height == height {
            return;
        }
        self.intrinsic_height = height;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_layout_size(&mut self, width: f32, height: f32) {
        if self.layout_width == width && self.layout_height == height {
            return;
        }
        self.layout_width = width;
        self.layout_height = height;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_anchor(&mut self, x: f32, y: f32) {
        self.anchor.x = x;
        self.anchor.y = y;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_anchor_x(&mut self, x: f32) {
        self.anchor.x = x;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_anchor_y(&mut self, y: f32) {
        self.anchor.y = y;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_pivot(&mut self, x: f32, y: f32) {
        self.pivot.x = x;
        self.pivot.y = y;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_pivot_x(&mut self, x: f32) {
        self.pivot.x = x;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_pivot_y(&mut self, y: f32) {
        self.pivot.y = y;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_translate(&mut self, x: f32, y: f32) {
        self.translate.x = x;
        self.translate.y = y;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_layout_position(&mut self, x: f32, y: f32) {
        if self.parent_controls_layout && self.layout_position.x == x && self.layout_position.y == y
        {
            return;
        }
        self.layout_position.x = x;
        self.layout_position.y = y;
        self.parent_controls_layout = true;
        self._update_id += 1;
    }
    #[inline]
    pub fn clear_layout_position(&mut self) {
        if !self.parent_controls_layout {
            return;
        }
        self.layout_position = Point::default();
        self.parent_controls_layout = false;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_exclude_from_layout(&mut self, exclude_from_layout: bool) {
        if self.exclude_from_layout == exclude_from_layout {
            return;
        }
        self.exclude_from_layout = exclude_from_layout;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_x(&mut self, x: f32) {
        self.translate.x = x;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_y(&mut self, y: f32) {
        self.translate.y = y;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_scale(&mut self, x: f32, y: f32) {
        self.scale.x = x;
        self.scale.y = y;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_scale_x(&mut self, x: f32) {
        self.scale.x = x;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_scale_y(&mut self, y: f32) {
        self.scale.y = y;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_rotation(&mut self, radian: f32) {
        self.rotation = radian;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_skew(&mut self, x: f32, y: f32) {
        self.skew.x = x;
        self.skew.y = y;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_skew_x(&mut self, x: f32) {
        self.skew.x = x;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_skew_y(&mut self, y: f32) {
        self.skew.y = y;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_tint(&mut self, color: Color) {
        self.tint = color;
        self._update_id += 1;
    }
    #[inline]
    pub fn set_opacity(&mut self, opacity: f32) {
        self.opacity = opacity.clamp(0.0, 1.0);
        self._update_id += 1;
    }
    #[inline]
    pub fn set_interactive(&mut self, interactive: bool) {
        self.interactive = interactive;
    }
    #[inline]
    pub fn set_hit_test_self(&mut self, hit_test_self: bool) {
        self.hit_test_self = hit_test_self;
    }
    #[inline]
    pub fn set_cursor(&mut self, cursor: Option<MoyuCursor>) {
        self.cursor = cursor;
    }
    #[inline]
    pub fn set_z_index(&mut self, z_index: i32) {
        if self.z_index == z_index {
            return;
        }
        self.z_index = z_index;
        self._update_id += 1;
    }

    pub fn transform(&self) -> &Transform {
        &self.transform
    }
    pub fn global_transform(&self) -> &Transform {
        &self.global_transform
    }
    pub fn children(&self) -> &Vec<NodeLock> {
        &self.children
    }

    pub fn children_in_paint_order(&self) -> Vec<NodeLock> {
        let mut children = self.children.clone();
        children.sort_by_key(|child| child.read().base().z_index());
        children
    }

    // pub fn as_any(&self) -> &dyn Any {
    //     self
    // }

    // pub fn as_any_mut(&mut self) -> &mut dyn Any {
    //     self
    // }

    #[inline]
    pub fn update_properties(&mut self, props: &mut JSValue) {
        let props: NodeProps = match from_js(props) {
            Ok(v) => v,
            Err(err) => {
                warn!("Failed to convert JSValue to NodeProps: {:?}", err);
                return;
            }
        };

        apply_patch!(props.label => self.label, String::new());
        apply_patch!(props.x => |v| self.set_x(v), 0.0);
        apply_patch!(props.y => |v| self.set_y(v), 0.0);
        apply_patch!(props.scale => |v| self.set_scale(v, v), 1.0);
        apply_patch!(props.scale_x => |v| self.set_scale_x(v), 1.0);
        apply_patch!(props.scale_y => |v| self.set_scale_y(v), 1.0);
        apply_patch!(props.rotation => |v| self.set_rotation(v), 0.0);
        apply_patch!(props.skew => |v| self.set_skew(v, v), 0.0);
        apply_patch!(props.skew_x => |v| self.set_skew_x(v), 0.0);
        apply_patch!(props.skew_y => |v| self.set_skew_y(v), 0.0);
        apply_patch!(props.anchor => |point| self.set_anchor(point[0], point[1]), [0.0, 0.0]);
        apply_patch!(props.pivot => |point| self.set_pivot(point[0], point[1]), [0.0, 0.0]);
        apply_patch!(props.visible => |v| self.set_visible(v), true);
        apply_patch!(props.tint => |v| self.set_tint(v), Color::new(1.0, 1.0, 1.0, 1.0));
        apply_patch!(props.opacity => |v| self.set_opacity(v), 1.0);
        apply_patch!(props.interactive => |v| self.set_interactive(v), true);
        apply_patch!(props.hit_test_self => |v| self.set_hit_test_self(v), true);
        apply_patch!(props.cursor => |v| self.set_cursor(v), None);
        apply_patch!(props.z_index => |v| self.set_z_index(v), 0);
        apply_patch!(props.exclude_from_layout => |v| self.set_exclude_from_layout(v), false);
    }

    #[inline]
    pub fn get_child(&self, index: usize) -> Option<NodeLock> {
        if let Some(child) = self.children.get(index) {
            return Some(child.clone());
        }
        None
    }

    #[inline]
    pub fn add_child(&mut self, child: NodeLock) {
        self.children.push(child);
    }

    #[inline]
    pub fn insert_child(&mut self, index: usize, child: NodeLock) {
        self.children.insert(index, child);
    }

    #[inline]
    pub fn insert_child_before(&mut self, before_child: NodeLock, child: NodeLock) {
        let index = self
            .children
            .iter()
            .position(|item| Arc::ptr_eq(item, &before_child));
        if index.is_none() {
            warn!(
                "Cannot insert child before another one because the another child does not present in current children."
            );
        }
        self.children.insert(index.unwrap_or(0), child);
    }

    #[inline]
    pub fn remove_child(&mut self, child: NodeLock) -> Option<NodeLock> {
        if let Some(index) = self
            .children
            .iter()
            .position(|item| Arc::ptr_eq(item, &child))
        {
            return Some(self.children.remove(index));
        }
        None
    }

    #[inline]
    pub fn remove_child_at(&mut self, index: usize) -> Option<NodeLock> {
        if index < self.children.len() {
            return Some(self.children.remove(index));
        }
        None
    }

    #[inline]
    pub fn move_to(&mut self, x: f32, y: f32) {
        self.set_translate(x, y);
    }

    pub fn calculate_content_bounds(&mut self) {
        let mut bounds = Bound::new(0.0, 0.0, self.layout_width, self.layout_height);
        for child in &self.children {
            let child_read = child.read();
            let child_bounds = child_read
                .visible_bounds()
                .transform(child_read.base().transform());
            bounds = bounds.union(&child_bounds);
        }
        self.content_bounds = bounds;
        self.global_content_bounds = bounds.transform(&self.global_transform);
    }

    /// Recompute local/global transform and opacity when dirty or forced.
    /// Returns `true` if the node state was actually updated this frame.
    #[inline]
    pub fn update(&mut self, parent: &Self, force: bool) -> bool {
        if force || self._update_id != self._current_update_id {
            let x = self.translate.x;
            let y = self.translate.y;
            let rotation = self.rotation;
            let scale_x = self.scale.x;
            let scale_y = self.scale.y;
            let skew_x = self.skew.x;
            let skew_y = self.skew.y;

            let pivot_x = self.pivot.x * self.layout_width;
            let pivot_y = self.pivot.y * self.layout_height;
            let a = (rotation + skew_y).cos() * scale_x;
            let b = (rotation + skew_y).sin() * scale_x;
            let c = -(rotation - skew_x).sin() * scale_y;
            let d = (rotation - skew_x).cos() * scale_y;
            let transformed_pivot_x = (pivot_x * a) + (pivot_y * c);
            let transformed_pivot_y = (pivot_x * b) + (pivot_y * d);
            let (tx, ty) = if self.parent_controls_layout {
                (
                    self.layout_position.x + x + pivot_x - transformed_pivot_x,
                    self.layout_position.y + y + pivot_y - transformed_pivot_y,
                )
            } else {
                let anchor_x = self.anchor.x * parent.layout_width;
                let anchor_y = self.anchor.y * parent.layout_height;
                (
                    x + anchor_x - transformed_pivot_x,
                    y + anchor_y - transformed_pivot_y,
                )
            };

            self.transform.x_axis.x = a;
            self.transform.x_axis.y = b;
            self.transform.y_axis.x = c;
            self.transform.y_axis.y = d;
            self.transform.translation.x = tx;
            self.transform.translation.y = ty;

            // refresh global transform matrix
            let mut global_transform = *parent.global_transform();
            global_transform.multiply(self.transform);
            self.global_transform = global_transform;

            // refresh global opacity
            self.global_opacity = self.opacity * parent.global_opacity;

            self._current_update_id = self._update_id;
            self._need_update_vertices = true;

            // mark all children pend update
            for child in self.children.iter() {
                let mut child = child.write();
                child.base_mut().pend_update();
            }

            true
        } else {
            false
        }
    }
}

use serde::{Deserialize, Serialize};
#[derive(Debug, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export, optional_fields)]
pub struct NodeProps {
    pub label: Patch<String>,
    pub anchor: Patch<[f32; 2]>,
    pub pivot: Patch<[f32; 2]>,
    pub x: Patch<f32>,
    pub y: Patch<f32>,
    pub scale: Patch<f32>,
    pub scale_x: Patch<f32>,
    pub scale_y: Patch<f32>,
    pub rotation: Patch<f32>,
    pub skew: Patch<f32>,
    pub skew_x: Patch<f32>,
    pub skew_y: Patch<f32>,
    pub visible: Patch<bool>,
    #[ts(type = "string", optional)]
    pub tint: Patch<Color>,
    pub opacity: Patch<f32>,
    pub interactive: Patch<bool>,
    pub hit_test_self: Patch<bool>,
    pub cursor: Patch<Option<MoyuCursor>>,
    pub z_index: Patch<i32>,
    pub exclude_from_layout: Patch<bool>,
}

impl Drop for NodeBase {
    fn drop(&mut self) {
        dispatch_event(NodeEvent::Destory { target_id: self.id });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::Container;
    use crate::traits::{Node, NodeBaseTrait};

    #[test]
    fn children_in_paint_order_is_stable_and_supports_negative_values() {
        let mut parent = Container::default();
        let first = Container::new("first".into()).into_node_lock();
        let second = Container::new("second".into()).into_node_lock();
        let third = Container::new("third".into()).into_node_lock();

        first.write().base_mut().set_z_index(10);
        second.write().base_mut().set_z_index(-1);
        third.write().base_mut().set_z_index(10);
        parent.base_mut().add_child(first.clone());
        parent.base_mut().add_child(second.clone());
        parent.base_mut().add_child(third.clone());

        let order = parent.base().children_in_paint_order();
        assert!(Arc::ptr_eq(&order[0], &second));
        assert!(Arc::ptr_eq(&order[1], &first));
        assert!(Arc::ptr_eq(&order[2], &third));

        third.write().base_mut().set_z_index(-2);
        let order = parent.base().children_in_paint_order();
        assert!(Arc::ptr_eq(&order[0], &third));
        assert!(Arc::ptr_eq(&order[1], &second));
        assert!(Arc::ptr_eq(&order[2], &first));
    }

    #[test]
    fn node_update_reports_whether_state_changed() {
        let parent = Container::new("parent".into());
        let mut child = Container::new("child".into());

        assert!(child.base_mut().update(parent.base(), true));
        assert!(!child.base_mut().update(parent.base(), false));

        child.base_mut().set_x(12.0);
        assert!(child.base_mut().update(parent.base(), false));
        assert!(!child.base_mut().update(parent.base(), false));
    }
}
