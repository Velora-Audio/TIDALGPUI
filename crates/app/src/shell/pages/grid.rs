//! O grid virtualizado que rola com a página: itens de mesmo tamanho que
//! quebram linha na largura que houver, montando só as linhas que caem no
//! recorte do ancestral que rola, mais a folga (o par em colunas da
//! [`super::page_list`]).

use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, Pixels, Size, Style, Window, point, px, relative, size,
};

use super::page_list::rows_in;

type RenderItem = Box<dyn FnMut(usize, &mut Window, &mut App) -> AnyElement>;

/// O grid de `count` itens.
pub(super) struct PageGrid {
    id: ElementId,
    count: usize,
    item: Size<Pixels>,
    gap: Pixels,
    render: RenderItem,
}

/// Monta um [`PageGrid`]; `render` recebe só os índices à vista.
pub(super) fn page_grid(
    id: impl Into<ElementId>,
    count: usize,
    item: Size<Pixels>,
    gap: Pixels,
    render: impl FnMut(usize, &mut Window, &mut App) -> AnyElement + 'static,
) -> PageGrid {
    PageGrid {
        id: id.into(),
        count,
        item,
        gap,
        render: Box::new(render),
    }
}

/// Quantas colunas cabem em `width` (pelo menos uma).
fn columns(width: Pixels, item: Pixels, gap: Pixels) -> usize {
    (((width + gap) / (item + gap)).floor() as usize).max(1)
}

/// A altura de `count` itens em `columns` colunas.
fn height(count: usize, columns: usize, item: Pixels, gap: Pixels) -> Pixels {
    let rows = count.div_ceil(columns);
    if rows == 0 {
        return px(0.);
    }
    item * rows as f32 + gap * (rows - 1) as f32
}

impl Element for PageGrid {
    type RequestLayoutState = ();
    type PrepaintState = Vec<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.flex_shrink = 0.;
        let (count, item, gap) = (self.count, self.item, self.gap);
        let layout = window.request_measured_layout(style, move |known, available, _, _| {
            let width = known.width.unwrap_or(match available.width {
                AvailableSpace::Definite(width) => width,
                _ => item.width,
            });
            let columns = columns(width, item.width, gap);
            size(width, height(count, columns, item.height, gap))
        });
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let columns = columns(bounds.size.width, self.item.width, self.gap);
        let pitch = point(self.item.width + self.gap, self.item.height + self.gap);
        let mask = window.content_mask().bounds;
        let rows = rows_in(
            mask.top() - bounds.top(),
            mask.bottom() - bounds.top(),
            pitch.y,
            self.count.div_ceil(columns),
        );
        let available = size(
            AvailableSpace::Definite(self.item.width),
            AvailableSpace::Definite(self.item.height),
        );
        let visible = rows.start * columns..(rows.end * columns).min(self.count);
        visible
            .map(|index| {
                let mut element = (self.render)(index, window, cx);
                element.layout_as_root(available, window, cx);
                let origin = bounds.origin
                    + point(
                        pitch.x * (index % columns) as f32,
                        pitch.y * (index / columns) as f32,
                    );
                element.prepaint_at(origin, window, cx);
                element
            })
            .collect()
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _layout: &mut (),
        items: &mut Vec<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for item in items {
            item.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_wraps_like_the_cards_did() {
        let (item, gap) = (px(232.), px(16.));
        assert_eq!(columns(px(100.), item, gap), 1);
        assert_eq!(columns(px(479.), item, gap), 1);
        assert_eq!(columns(px(480.), item, gap), 2);
        assert_eq!(columns(px(1500.), item, gap), 6);
        assert_eq!(height(0, 3, px(300.), gap), px(0.));
        assert_eq!(height(7, 3, px(300.), gap), px(932.));
    }
}
