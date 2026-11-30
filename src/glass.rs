//! The glass: whatever is behind the dock, seen through a tinted, rounded
//! pane with a bright rim. Windows' compositor draws all of it, and draws it
//! again only when the screen behind changes; this program paints nothing.

use windows::core::{h, implement, Interface, Result, GUID, HSTRING, PCWSTR};
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{
    IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectSource_Impl, IGraphicsEffect_Impl,
};
use windows::UI::Color;
use windows::UI::Composition::{
    CompositionBackdropBrush, CompositionBrush, CompositionEffectSourceParameter,
    CompositionLinearGradientBrush, CompositionRoundedRectangleGeometry, CompositionSpriteShape,
    Compositor, ContainerVisual, SpriteVisual,
};
use windows::Win32::Foundation::{E_BOUNDS, E_INVALIDARG};
use windows::Win32::Graphics::Direct2D::CLSID_D2D1Saturation;
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl, GRAPHICS_EFFECT_PROPERTY_MAPPING,
};
use windows_numerics::Vector2;

/// How much stronger colours are behind the glass; 1 leaves them as they are.
const VIVID: f32 = 1.7;
/// Width of the bright rim at 100% display scale.
const RIM: f32 = 1.5;

/// `(position, opacity)` from the top of the glass to the bottom.
type Fade = [(f32, f32); 3];

/// The wash over the glass at its clearest and at its most tinted: white in
/// the light look, black in the dark one.
const LIGHT_WASH: [Fade; 2] =
    [[(0.0, 0.10), (0.45, 0.02), (1.0, 0.06)], [(0.0, 0.70), (0.45, 0.58), (1.0, 0.64)]];
const DARK_WASH: [Fade; 2] =
    [[(0.0, 0.03), (0.45, 0.06), (1.0, 0.10)], [(0.0, 0.62), (0.45, 0.68), (1.0, 0.74)]];
/// Light caught by the rim: brightest along the top edge.
const LIGHT_RIM: Fade = [(0.0, 0.80), (0.5, 0.18), (1.0, 0.45)];
const DARK_RIM: Fade = [(0.0, 0.50), (0.5, 0.10), (1.0, 0.28)];

pub struct Glass {
    compositor: Compositor,
    root: ContainerVisual,
    outline: CompositionRoundedRectangleGeometry,
    rim: CompositionRoundedRectangleGeometry,
    stroke: CompositionSpriteShape,
    wash: SpriteVisual,
}

impl Glass {
    pub fn new(compositor: &Compositor) -> Result<Glass> {
        let root = compositor.CreateContainerVisual()?;
        let outline = compositor.CreateRoundedRectangleGeometry()?;
        root.SetClip(&compositor.CreateGeometricClipWithGeometry(&outline)?)?;
        let whole = Vector2 { X: 1.0, Y: 1.0 };

        let behind = compositor.CreateSpriteVisual()?;
        behind.SetRelativeSizeAdjustment(whole)?;
        behind.SetBrush(&backdrop(compositor)?)?;

        let wash = compositor.CreateSpriteVisual()?;
        wash.SetRelativeSizeAdjustment(whole)?;

        let rim = compositor.CreateRoundedRectangleGeometry()?;
        let stroke = compositor.CreateSpriteShapeWithGeometry(&rim)?;
        let edge = compositor.CreateShapeVisual()?;
        edge.SetRelativeSizeAdjustment(whole)?;
        edge.Shapes()?.Append(&stroke)?;

        let children = root.Children()?;
        children.InsertAtTop(&behind)?;
        children.InsertAtTop(&wash)?;
        children.InsertAtTop(&edge)?;
        Ok(Glass { compositor: compositor.clone(), root, outline, rim, stroke, wash })
    }

    /// The pane. Whoever places it sets its size, and the sizes of
    /// `outline` and `rim`, which must follow it.
    pub fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    /// The shape the pane is cut to; as large as the pane.
    pub fn outline(&self) -> &CompositionRoundedRectangleGeometry {
        &self.outline
    }

    /// The path of the bright rim; smaller than the pane by the returned
    /// value of `shape` in each direction.
    pub fn rim(&self) -> &CompositionRoundedRectangleGeometry {
        &self.rim
    }

    /// Sets the corners and the rim's width, and returns that width.
    pub fn shape(&self, radius: f32, scale: f32) -> Result<f32> {
        self.outline.SetCornerRadius(Vector2 { X: radius, Y: radius })?;
        // The stroke is centred on its path, so the path sits half a stroke
        // inside the glass.
        let thickness = RIM * scale;
        let inset = thickness / 2.0;
        self.stroke.SetStrokeThickness(thickness)?;
        self.rim.SetOffset(Vector2 { X: inset, Y: inset })?;
        self.rim.SetCornerRadius(Vector2 { X: radius - inset, Y: radius - inset })?;
        Ok(thickness)
    }

    /// Colours the glass for the light or dark look. `amount` runs from 0,
    /// clear, to 1, tinted so far that little of the screen behind shows.
    pub fn look(&self, dark: bool, amount: f32) -> Result<()> {
        let amount = amount.clamp(0.0, 1.0);
        let (shade, [clear, tinted], rim) = match dark {
            true => (0, &DARK_WASH, &DARK_RIM),
            false => (255, &LIGHT_WASH, &LIGHT_RIM),
        };
        let mut wash = *clear;
        for (stop, end) in wash.iter_mut().zip(tinted) {
            stop.1 += (end.1 - stop.1) * amount;
        }
        self.wash.SetBrush(&downward(&self.compositor, shade, &wash)?)?;
        self.stroke.SetStrokeBrush(&downward(&self.compositor, 255, rim)?)
    }
}

/// A brush that fades between greys of one `shade` at the given opacities
/// from the top of what it fills to the bottom.
fn downward(compositor: &Compositor, shade: u8, fade: &Fade) -> Result<CompositionLinearGradientBrush> {
    let brush = compositor.CreateLinearGradientBrush()?;
    brush.SetStartPoint(Vector2 { X: 0.5, Y: 0.0 })?;
    brush.SetEndPoint(Vector2 { X: 0.5, Y: 1.0 })?;
    let list = brush.ColorStops()?;
    for &(position, opacity) in fade {
        let colour = Color { A: (opacity * 255.0) as u8, R: shade, G: shade, B: shade };
        list.Append(&compositor.CreateColorGradientStopWithOffsetAndColor(position, colour)?)?;
    }
    Ok(brush)
}

/// The screen behind the window, with its colours strengthened. Falls back
/// to the plain screen behind if this Windows cannot build the effect.
fn backdrop(compositor: &Compositor) -> Result<CompositionBrush> {
    let behind = compositor.CreateHostBackdropBrush()?;
    vivid(compositor, &behind).or_else(|_| behind.cast())
}

fn vivid(compositor: &Compositor, behind: &CompositionBackdropBrush) -> Result<CompositionBrush> {
    let name = h!("behind");
    let effect: IGraphicsEffect = Effect {
        id: CLSID_D2D1Saturation,
        properties: vec![PropertyValue::CreateSingle(VIVID)?.cast()?],
        sources: vec![CompositionEffectSourceParameter::Create(name)?.cast()?],
    }
    .into();
    let brush = compositor.CreateEffectFactory(&effect)?.CreateBrush()?;
    brush.SetSourceParameter(name, behind)?;
    brush.cast()
}

/// A Direct2D effect described to the compositor, which builds and runs it.
#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct Effect {
    id: GUID,
    properties: Vec<IPropertyValue>,
    sources: Vec<IGraphicsEffectSource>,
}

impl IGraphicsEffectSource_Impl for Effect_Impl {}

impl IGraphicsEffect_Impl for Effect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(HSTRING::from("effect"))
    }

    fn SetName(&self, _name: &HSTRING) -> Result<()> {
        Ok(())
    }
}

impl IGraphicsEffectD2D1Interop_Impl for Effect_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(self.id)
    }

    // Only asked for properties that are animated by name; none are.
    fn GetNamedPropertyMapping(
        &self,
        _name: &PCWSTR,
        _index: *mut u32,
        _mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> Result<()> {
        Err(E_INVALIDARG.into())
    }

    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(self.properties.len() as u32)
    }

    fn GetProperty(&self, index: u32) -> Result<IPropertyValue> {
        self.properties.get(index as usize).cloned().ok_or_else(|| E_BOUNDS.into())
    }

    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        self.sources.get(index as usize).cloned().ok_or_else(|| E_BOUNDS.into())
    }

    fn GetSourceCount(&self) -> Result<u32> {
        Ok(self.sources.len() as u32)
    }
}
