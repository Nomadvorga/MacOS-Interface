//! Everything the dock shows, as a tree of things the compositor draws and
//! moves by itself.
//!
//! Each item has a resting place (`x`, `w`). Where it really is on screen is
//! a formula the compositor works out from that place, the pointer (`p`)
//! and how far the row is swollen (`a`); see `Plan::warp`, which is the same
//! formula in Rust. So following the pointer costs this program one number
//! per mouse move, and every motion runs at the screen's own rate.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use windows::core::{h, Interface, Result, HSTRING};
use windows::Foundation::TimeSpan;
use windows::UI::Color;
use windows::UI::Composition::{
    AnimationIterationBehavior, CompositionEasingFunction, CompositionPropertySet,
    CompositionStretch, CompositionSurfaceBrush, Compositor, ContainerVisual, ExpressionAnimation,
    SpriteVisual, Visual,
};
use windows_numerics::{Vector2, Vector3};

use crate::apps;
use crate::draw::{Painter, Pixels};
use crate::glass::Glass;
use crate::layout::Plan;
use crate::shade;

/// Lengths of the motions, in units of 100 nanoseconds.
const SWELL: i64 = 1_600_000;
const SETTLE: i64 = 2_600_000;
const MOVE: i64 = 2_800_000;
const SLIDE: i64 = 3_000_000;
const JUMP: i64 = 6_400_000;
const LAND: i64 = 1_800_000;
/// A starting app's icon stops jumping after this many jumps.
const JUMPS: i32 = 14;
/// The shell is asked for icons this many pixels square, its largest kind,
/// and they are scaled down from that.
const SOURCE: u32 = 256;

/// What an item looks like.
pub enum Art<'a> {
    /// The tile that opens the Start menu.
    Start,
    /// The tile that opens Launchpad.
    Launchpad,
    /// The shell's icon for this app or place.
    Shell(&'a str),
    Divider,
}

pub struct Piece<'a> {
    pub key: &'a str,
    pub art: Art<'a>,
    pub name: &'a str,
    pub running: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Look {
    pub dark: bool,
    /// From 0, clear, to 1, tinted.
    pub glass: f32,
    pub scale: f32,
    pub magnify: f32,
    /// Open apps have a dot under them.
    pub dots: bool,
}

struct Tile {
    key: String,
    /// Resting place: `x` and `w`.
    place: CompositionPropertySet,
    parts: Vec<Visual>,
    /// The icon, which jumps while its app starts.
    body: Option<ContainerVisual>,
    /// Darkens the icon while it is pressed.
    shade: Option<SpriteVisual>,
    dot: Option<SpriteVisual>,
    label: Option<(CompositionSurfaceBrush, f32, f32)>,
}

pub struct Scene {
    compositor: Compositor,
    painter: Rc<Painter>,
    root: ContainerVisual,
    /// Everything; slides down when the dock hides.
    dock: ContainerVisual,
    glass: Glass,
    /// The shadow around the glass.
    shadow: SpriteVisual,
    /// The glass's resting place.
    pane: CompositionPropertySet,
    /// `p`, the pointer, and `a`, how far the row is swollen.
    state: CompositionPropertySet,
    items: ContainerVisual,
    label: SpriteVisual,
    tiles: Vec<Tile>,
    leaving: Vec<Tile>,
    plan: Option<Plan>,
    look: Look,
    dot: Option<CompositionSurfaceBrush>,
    /// Icons as the shell gave them, kept while `keeping` so that the dock
    /// can be rebuilt many times a second as a slider moves.
    icons: RefCell<HashMap<String, Rc<Pixels>>>,
    keeping: Cell<bool>,
    ease: CompositionEasingFunction,
    rise: CompositionEasingFunction,
    fall: CompositionEasingFunction,
}

/// The formula for where the resting position `x` is on screen.
fn warp(x: &str) -> String {
    format!("({x} + state.a * push * Sin(Clamp(({x} - state.p) / reach, -1, 1) * 1.5707963))")
}

fn span(length: i64) -> TimeSpan {
    TimeSpan { Duration: length }
}

fn flat(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn at(x: f32, y: f32) -> Vector3 {
    Vector3 { X: x, Y: y, Z: 0.0 }
}

impl Scene {
    pub fn new(compositor: &Compositor, painter: Rc<Painter>, look: Look) -> Result<Scene> {
        let root = compositor.CreateContainerVisual()?;
        let dock = compositor.CreateContainerVisual()?;
        let glass = Glass::new(compositor)?;
        glass.look(look.dark, look.glass)?;
        let shadow = compositor.CreateSpriteVisual()?;
        let items = compositor.CreateContainerVisual()?;
        let label = compositor.CreateSpriteVisual()?;
        label.SetOpacity(0.0)?;
        for layer in [&root, &dock, &items] {
            layer.SetRelativeSizeAdjustment(flat(1.0, 1.0))?;
        }

        root.Children()?.InsertAtTop(&dock)?;
        let layers = dock.Children()?;
        layers.InsertAtTop(&shadow)?;
        layers.InsertAtTop(glass.visual())?;
        layers.InsertAtTop(&items)?;
        layers.InsertAtTop(&label)?;

        let pane = compositor.CreatePropertySet()?;
        pane.InsertScalar(h!("x"), 0.0)?;
        pane.InsertScalar(h!("w"), 0.0)?;
        let state = compositor.CreatePropertySet()?;
        state.InsertScalar(h!("p"), 0.0)?;
        state.InsertScalar(h!("a"), 0.0)?;

        let curve = |x1, y1, x2, y2| -> Result<CompositionEasingFunction> {
            compositor.CreateCubicBezierEasingFunction(flat(x1, y1), flat(x2, y2))?.cast()
        };
        Ok(Scene {
            compositor: compositor.clone(),
            painter,
            root,
            dock,
            glass,
            shadow,
            pane,
            state,
            items,
            label,
            tiles: Vec::new(),
            leaving: Vec::new(),
            plan: None,
            look,
            dot: None,
            icons: RefCell::new(HashMap::new()),
            keeping: Cell::new(false),
            ease: curve(0.25, 0.1, 0.25, 1.0)?,
            // Thrown up and pulled back down, as by gravity.
            rise: curve(0.2, 0.6, 0.35, 1.0)?,
            fall: curve(0.65, 0.0, 0.8, 0.4)?,
        })
    }

    pub fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    /// A formula over the swelling state and one resting place.
    fn formula(
        &self,
        text: &str,
        place: &CompositionPropertySet,
        plan: &Plan,
        numbers: &[(&str, f32)],
    ) -> Result<ExpressionAnimation> {
        let formula = self.compositor.CreateExpressionAnimationWithExpression(&HSTRING::from(text))?;
        formula.SetReferenceParameter(h!("state"), &self.state)?;
        formula.SetReferenceParameter(h!("tile"), place)?;
        formula.SetScalarParameter(h!("push"), plan.push)?;
        formula.SetScalarParameter(h!("reach"), plan.reach)?;
        for (name, value) in numbers {
            formula.SetScalarParameter(&HSTRING::from(*name), *value)?;
        }
        Ok(formula)
    }

    /// Changes one number of a resting place, gliding there if `animate`.
    fn set(&self, place: &CompositionPropertySet, name: &HSTRING, value: f32, animate: bool) -> Result<()> {
        if !animate {
            let _ = place.StopAnimation(name);
            return place.InsertScalar(name, value);
        }
        let glide = self.compositor.CreateScalarKeyFrameAnimation()?;
        glide.InsertKeyFrameWithEasingFunction(1.0, value, &self.ease)?;
        glide.SetDuration(span(MOVE))?;
        place.StartAnimation(name, &glide)
    }

    fn fade(&self, visual: &Visual, opacity: f32, length: i64) -> Result<()> {
        let fade = self.compositor.CreateScalarKeyFrameAnimation()?;
        fade.InsertKeyFrameWithEasingFunction(1.0, opacity, &self.ease)?;
        fade.SetDuration(span(length))?;
        visual.StartAnimation(h!("Opacity"), &fade)
    }

    /// Takes up a new painter after the graphics card lost what the old
    /// one painted; the next `show` paints everything anew.
    pub fn repaint(&mut self, painter: Rc<Painter>) {
        self.plan = None;
        self.painter = painter;
    }

    /// Changes the look; the next `show` builds everything anew.
    pub fn restyle(&mut self, look: Look) -> Result<()> {
        self.look = look;
        self.plan = None;
        self.glass.look(look.dark, look.glass)
    }

    /// Changes only how clear the glass is, which needs nothing rebuilt.
    pub fn tint(&mut self, glass: f32) -> Result<()> {
        self.look.glass = glass;
        self.glass.look(self.look.dark, glass)
    }

    /// Keeps the icons the shell hands over, or lets them go again.
    pub fn keep_icons(&self, keep: bool) {
        self.keeping.set(keep);
        if !keep {
            self.icons.borrow_mut().clear();
        }
    }

    unsafe fn shell_icon(&self, id: &str) -> Option<Rc<Pixels>> {
        if let Some(kept) = self.icons.borrow().get(id) {
            return Some(kept.clone());
        }
        let icon = Rc::new(apps::icon(id, SOURCE)?);
        if self.keeping.get() {
            self.icons.borrow_mut().insert(id.to_string(), icon.clone());
        }
        Some(icon)
    }

    /// Shows these items, laid out by `plan`. Items already shown keep their
    /// pictures and glide to their new places if `animate`; new ones grow
    /// in and missing ones shrink away.
    pub unsafe fn show(&mut self, pieces: &[Piece], plan: &Plan, animate: bool) -> Result<()> {
        let same_sizes = self.plan.as_ref().is_some_and(|old| {
            old.icon == plan.icon && old.height == plan.height && old.push == plan.push
        });
        let animate = animate && same_sizes;
        if !same_sizes {
            for tile in self.tiles.drain(..).chain(self.leaving.drain(..)) {
                for part in &tile.parts {
                    self.items.Children()?.Remove(part)?;
                }
            }
            self.frame(plan)?;
        }

        let mut old = std::mem::take(&mut self.tiles);
        for (piece, slot) in pieces.iter().zip(&plan.slots) {
            let tile = match old.iter().position(|tile| tile.key == piece.key) {
                Some(found) => {
                    let tile = old.remove(found);
                    self.set(&tile.place, h!("x"), slot.left, animate)?;
                    self.set(&tile.place, h!("w"), slot.width, animate)?;
                    tile
                }
                None => {
                    let tile = self.tile(piece, plan)?;
                    tile.place.InsertScalar(h!("x"), slot.left)?;
                    self.set(&tile.place, h!("w"), slot.width, animate)?;
                    tile
                }
            };
            if let Some(dot) = &tile.dot {
                dot.SetOpacity(if piece.running && self.look.dots { 1.0 } else { 0.0 })?;
            }
            self.tiles.push(tile);
        }
        for tile in old {
            if animate {
                self.set(&tile.place, h!("w"), 0.0, true)?;
                for part in &tile.parts {
                    self.fade(part, 0.0, MOVE)?;
                }
                self.leaving.push(tile);
            } else {
                for part in &tile.parts {
                    self.items.Children()?.Remove(part)?;
                }
            }
        }

        self.set(&self.pane, h!("x"), plan.pill.left, animate)?;
        self.set(&self.pane, h!("w"), plan.pill.width, animate)?;
        self.label.SetOpacity(0.0)?;
        self.plan = Some(plan.clone());
        Ok(())
    }

    /// Takes away the items that have finished shrinking.
    pub fn clear_away(&mut self) -> Result<()> {
        for tile in self.leaving.drain(..) {
            for part in &tile.parts {
                self.items.Children()?.Remove(part)?;
            }
        }
        Ok(())
    }

    /// Fits the glass to a plan with new sizes.
    unsafe fn frame(&mut self, plan: &Plan) -> Result<()> {
        self.glass.shape(&self.painter, plan.radius, self.look.scale, self.look.dark)?;
        let left = warp("tile.x");
        let right = warp("(tile.x + tile.w)");
        let tall = [("tall", plan.pill_height), ("shade", plan.shadow), ("top", plan.pill_top)];
        let size = format!("Vector2({right} - {left}, tall)");

        // The shadow lies around the glass and follows it.
        let dark = shade::shadow(plan.radius, plan.shadow);
        let picture = self.painter.icon(&dark, dark.width as f32)?;
        picture.SetStretch(CompositionStretch::Fill)?;
        let stretched = self.compositor.CreateNineGridBrush()?;
        stretched.SetSource(&picture)?;
        stretched.SetInsets((plan.radius + plan.shadow).ceil())?;
        self.shadow.SetBrush(&stretched)?;
        let around = format!("Vector3({left} - shade, top - shade, 0)");
        let larger = format!("Vector2({right} - {left} + 2 * shade, tall + 2 * shade)");
        self.shadow.StartAnimation(h!("Offset"), &self.formula(&around, &self.pane, plan, &tall)?)?;
        self.shadow.StartAnimation(h!("Size"), &self.formula(&larger, &self.pane, plan, &tall)?)?;

        let pane = self.glass.visual();
        pane.StartAnimation(h!("Offset"), &self.formula(&format!("Vector3({left}, top, 0)"), &self.pane, plan, &tall)?)?;
        pane.StartAnimation(h!("Size"), &self.formula(&size, &self.pane, plan, &tall)?)?;
        self.glass.outline().StartAnimation(h!("Size"), &self.formula(&size, &self.pane, plan, &tall)?)?;

        self.dot = Some(self.painter.dot(plan.dot, self.look.dark)?);
        let _ = self.dock.StopAnimation(h!("Offset"));
        self.dock.SetOffset(at(0.0, 0.0))
    }

    unsafe fn tile(&self, piece: &Piece, plan: &Plan) -> Result<Tile> {
        let compositor = &self.compositor;
        let place = compositor.CreatePropertySet()?;
        place.InsertScalar(h!("x"), 0.0)?;
        place.InsertScalar(h!("w"), 0.0)?;
        let left = warp("tile.x");
        let right = warp("(tile.x + tile.w)");
        let middle = format!("(({left}) + ({right})) / 2");
        let mut tile =
            Tile { key: piece.key.to_string(), place, parts: Vec::new(), body: None, shade: None, dot: None, label: None };

        if let Art::Divider = piece.art {
            let tall = (plan.icon * 0.78).round();
            let line = compositor.CreateSpriteVisual()?;
            line.SetSize(flat(plan.line, tall))?;
            let ink = match self.look.dark {
                true => Color { A: 70, R: 255, G: 255, B: 255 },
                false => Color { A: 56, R: 0, G: 0, B: 0 },
            };
            line.SetBrush(&compositor.CreateColorBrushWithColor(ink)?)?;
            let top = plan.icon_top + ((plan.icon - tall) / 2.0).round();
            let along = format!("Vector3(Round({middle} - half), top, 0)");
            line.StartAnimation(
                h!("Offset"),
                &self.formula(&along, &tile.place, plan, &[("half", plan.line / 2.0), ("top", top)])?,
            )?;
            self.items.Children()?.InsertAtTop(&line)?;
            tile.parts.push(line.cast()?);
            return Ok(tile);
        }

        // Painted at the largest size it is ever shown at, so that it stays
        // sharp when the pointer is on it.
        let side = plan.icon;
        let finest = (side * self.look.magnify.max(1.0)).ceil();
        let picture = match piece.art {
            Art::Start => self.painter.start(finest).ok(),
            Art::Launchpad => self.painter.launchpad(finest).ok(),
            Art::Shell(id) => {
                self.shell_icon(id).and_then(|pixels| self.painter.icon(&pixels, finest).ok())
            }
            Art::Divider => None,
        };

        // Grows from its bottom left corner, which the formula keeps on the
        // row's base line.
        let holder = compositor.CreateContainerVisual()?;
        holder.SetSize(flat(side, side))?;
        holder.SetCenterPoint(at(0.0, side))?;
        let stand = format!("Vector3({left}, top, 0)");
        holder.StartAnimation(h!("Offset"), &self.formula(&stand, &tile.place, plan, &[("top", plan.icon_top)])?)?;
        let grown = format!("(({right}) - ({left})) / side");
        let grow = format!("Vector3({grown}, {grown}, 1)");
        holder.StartAnimation(h!("Scale"), &self.formula(&grow, &tile.place, plan, &[("side", side)])?)?;

        let body = compositor.CreateContainerVisual()?;
        body.SetSize(flat(side, side))?;
        let face = compositor.CreateSpriteVisual()?;
        face.SetSize(flat(side, side))?;
        let shade = compositor.CreateSpriteVisual()?;
        shade.SetSize(flat(side, side))?;
        shade.SetOpacity(0.0)?;
        match &picture {
            Some(picture) => {
                face.SetBrush(picture)?;
                let dark = compositor.CreateMaskBrush()?;
                dark.SetSource(&compositor.CreateColorBrushWithColor(Color { A: 96, R: 0, G: 0, B: 0 })?)?;
                dark.SetMask(picture)?;
                shade.SetBrush(&dark)?;
            }
            // An app whose icon cannot be read still gets a place.
            None => face.SetBrush(&compositor.CreateColorBrushWithColor(Color { A: 90, R: 128, G: 128, B: 128 })?)?,
        }
        body.Children()?.InsertAtTop(&face)?;
        body.Children()?.InsertAtTop(&shade)?;
        holder.Children()?.InsertAtTop(&body)?;

        let dot = compositor.CreateSpriteVisual()?;
        dot.SetSize(flat(plan.dot, plan.dot))?;
        if let Some(picture) = &self.dot {
            dot.SetBrush(picture)?;
        }
        let under = format!("Vector3({middle} - half, top, 0)");
        dot.StartAnimation(
            h!("Offset"),
            &self.formula(&under, &tile.place, plan, &[("half", plan.dot / 2.0), ("top", plan.dot_top)])?,
        )?;

        self.items.Children()?.InsertAtTop(&holder)?;
        self.items.Children()?.InsertAtTop(&dot)?;
        tile.parts.push(holder.cast()?);
        tile.parts.push(dot.cast()?);
        tile.body = Some(body);
        tile.shade = Some(shade);
        tile.dot = Some(dot);
        tile.label = self.painter.label(piece.name, plan.label_height, self.look.scale, self.look.dark).ok();
        Ok(tile)
    }

    /// Tells the compositor where the pointer is along the row.
    pub fn pointer(&self, x: f32) -> Result<()> {
        self.state.InsertScalar(h!("p"), x)
    }

    /// Swells the row around the pointer, or lets it settle back.
    pub fn swell(&self, on: bool) -> Result<()> {
        let glide = self.compositor.CreateScalarKeyFrameAnimation()?;
        glide.InsertKeyFrameWithEasingFunction(1.0, if on { 1.0 } else { 0.0 }, &self.ease)?;
        glide.SetDuration(span(if on { SWELL } else { SETTLE }))?;
        self.state.StartAnimation(h!("a"), &glide)
    }

    /// Shows the name of the item under the pointer above it.
    pub fn name(&self, index: Option<usize>) -> Result<()> {
        let named = index.and_then(|index| self.tiles.get(index)).and_then(|tile| Some((tile, tile.label.as_ref()?)));
        let (Some((tile, (picture, width, height))), Some(plan)) = (named, &self.plan) else {
            return self.label.SetOpacity(0.0);
        };
        self.label.SetBrush(picture)?;
        self.label.SetSize(flat(*width, *height))?;
        let above = format!(
            "Vector3(Round(({} + {}) / 2 - half), top, 0)",
            warp("tile.x"),
            warp("(tile.x + tile.w)")
        );
        let numbers = [("half", width / 2.0), ("top", plan.label_bottom - height)];
        self.label.StartAnimation(h!("Offset"), &self.formula(&above, &tile.place, plan, &numbers)?)?;
        self.label.SetOpacity(1.0)
    }

    /// Darkens an icon while the mouse button is down on it.
    pub fn press(&self, index: usize, down: bool) -> Result<()> {
        match self.tiles.get(index).and_then(|tile| tile.shade.as_ref()) {
            Some(shade) => shade.SetOpacity(if down { 1.0 } else { 0.0 }),
            None => Ok(()),
        }
    }

    pub fn running(&self, index: usize, running: bool) -> Result<()> {
        match self.tiles.get(index).and_then(|tile| tile.dot.as_ref()) {
            Some(dot) => self.fade(&dot.cast()?, if running && self.look.dots { 1.0 } else { 0.0 }, SWELL),
            None => Ok(()),
        }
    }

    /// Makes an icon jump, as while its app starts, or lands it.
    pub fn jump(&self, key: &str, on: bool) -> Result<()> {
        let Some(body) = self.tiles.iter().find(|tile| tile.key == key).and_then(|tile| tile.body.as_ref()) else {
            return Ok(());
        };
        let height = self.plan.as_ref().map_or(0.0, |plan| plan.jump);
        let motion = self.compositor.CreateVector3KeyFrameAnimation()?;
        if on {
            motion.InsertKeyFrame(0.0, at(0.0, 0.0))?;
            motion.InsertKeyFrameWithEasingFunction(0.5, at(0.0, -height), &self.rise)?;
            motion.InsertKeyFrameWithEasingFunction(1.0, at(0.0, 0.0), &self.fall)?;
            motion.SetDuration(span(JUMP))?;
            motion.SetIterationBehavior(AnimationIterationBehavior::Count)?;
            motion.SetIterationCount(JUMPS)?;
        } else {
            motion.InsertKeyFrameWithEasingFunction(1.0, at(0.0, 0.0), &self.fall)?;
            motion.SetDuration(span(LAND))?;
        }
        body.StartAnimation(h!("Offset"), &motion)
    }

    /// Slides the whole dock off the bottom of the screen, or back.
    pub fn tuck(&self, away: bool) -> Result<()> {
        let Some(plan) = &self.plan else { return Ok(()) };
        let down = if away { plan.pill_height + plan.lift + 4.0 } else { 0.0 };
        let slide = self.compositor.CreateVector3KeyFrameAnimation()?;
        slide.InsertKeyFrameWithEasingFunction(1.0, at(0.0, down), &self.ease)?;
        slide.SetDuration(span(SLIDE))?;
        self.dock.StartAnimation(h!("Offset"), &slide)
    }
}
