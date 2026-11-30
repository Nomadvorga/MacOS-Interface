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
    Compositor, ContainerVisual,
};
use windows::Win32::Foundation::{E_BOUNDS, E_INVALIDARG};
use windows::Win32::Graphics::Direct2D::CLSID_D2D1Saturation;
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl, GRAPHICS_EFFECT_PROPERTY_MAPPING,
};
use windows_numerics::Vector2;

use crate::layout::Dock;

/// How much stronger colours are behind the glass; 1 leaves them as they are.
const VIVID: f32 = 1.7;
/// Width of the bright rim at 100% display scale.
const RIM: f32 = 1.5;

pub struct Glass {
    root: ContainerVisual,
    outline: CompositionRoundedRectangleGeometry,
    rim: CompositionRoundedRectangleGeometry,
    stroke: CompositionSpriteShape,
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

        // A light wash, a little stronger at the top and bottom, as if the
        // pane were thicker at its edges.
        let tint = compositor.CreateSpriteVisual()?;
        tint.SetRelativeSizeAdjustment(whole)?;
        tint.SetBrush(&downward(compositor, &[(0.0, 0.30), (0.45, 0.15), (1.0, 0.22)])?)?;

        // Light caught by the rim: brightest along the top edge.
        let rim = compositor.CreateRoundedRectangleGeometry()?;
        let stroke = compositor.CreateSpriteShapeWithGeometry(&rim)?;
        stroke.SetStrokeBrush(&downward(compositor, &[(0.0, 0.80), (0.5, 0.18), (1.0, 0.45)])?)?;
        let edge = compositor.CreateShapeVisual()?;
        edge.SetRelativeSizeAdjustment(whole)?;
        edge.Shapes()?.Append(&stroke)?;

        let children = root.Children()?;
        children.InsertAtTop(&behind)?;
        children.InsertAtTop(&tint)?;
        children.InsertAtTop(&edge)?;
        Ok(Glass { root, outline, rim, stroke })
    }

    pub fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    /// Gives the glass the dock's size and corners.
    pub fn fit(&self, dock: &Dock, scale: f32) -> Result<()> {
        let (width, height) = (dock.width as f32, dock.height as f32);
        self.root.SetSize(Vector2 { X: width, Y: height })?;
        self.outline.SetSize(Vector2 { X: width, Y: height })?;
        self.outline.SetCornerRadius(Vector2 { X: dock.radius, Y: dock.radius })?;

        // The stroke is centred on its path, so the path sits half a stroke
        // inside the glass.
        let thickness = RIM * scale;
        let inset = thickness / 2.0;
        self.stroke.SetStrokeThickness(thickness)?;
        self.rim.SetOffset(Vector2 { X: inset, Y: inset })?;
        self.rim.SetSize(Vector2 { X: width - thickness, Y: height - thickness })?;
        self.rim.SetCornerRadius(Vector2 { X: dock.radius - inset, Y: dock.radius - inset })
    }
}

/// A brush that fades between whites of the given `(position, opacity)`
/// from the top of what it fills to the bottom.
fn downward(compositor: &Compositor, stops: &[(f32, f32)]) -> Result<CompositionLinearGradientBrush> {
    let brush = compositor.CreateLinearGradientBrush()?;
    brush.SetStartPoint(Vector2 { X: 0.5, Y: 0.0 })?;
    brush.SetEndPoint(Vector2 { X: 0.5, Y: 1.0 })?;
    let list = brush.ColorStops()?;
    for &(position, opacity) in stops {
        let white = Color { A: (opacity * 255.0) as u8, R: 255, G: 255, B: 255 };
        list.Append(&compositor.CreateColorGradientStopWithOffsetAndColor(position, white)?)?;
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
