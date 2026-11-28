//! A lista virtualizada que rola com a página: ocupa na coluna a altura de
//! todas as linhas e monta só as que caem no recorte do ancestral que rola,
//! mais uma folga. Não tem rolagem própria, então cabe numa coluna de altura
//! automática (uma `v_virtual_list` ali mede zero).

use std::ops::Range;

use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, Pixels, Style, Window, point, px, relative, size,
};

/// Linhas montadas além do recorte, de cada lado (também as do grid).
const OVERSCAN: usize = 2;

type RenderRows = Box<dyn FnMut(Range<usize>, &mut Window, &mut App) -> Vec<AnyElement>>;

/// A lista de `count` linhas de mesma altura.
pub struct PageList {
    id: ElementId,
    count: usize,
    row_height: Pixels,
    render: RenderRows,
}

/// Monta uma [`PageList`]; `render` recebe só o intervalo à vista.
pub fn page_list(
    id: impl Into<ElementId>,
    count: usize,
    row_height: Pixels,
    render: impl FnMut(Range<usize>, &mut Window, &mut App) -> Vec<AnyElement> + 'static,
) -> PageList {
    PageList {
        id: id.into(),
        count,
        row_height,
        render: Box::new(render),
    }
}

/// As linhas que tocam o trecho `top..bottom` (medido do começo da lista),
/// com a folga.
pub(super) fn rows_in(
    top: Pixels,
    bottom: Pixels,
    row_height: Pixels,
    count: usize,
) -> Range<usize> {
    let first = (top.max(px(0.)) / row_height).floor() as usize;
    let end = (bottom.max(px(0.)) / row_height).ceil() as usize;
    let first = first.saturating_sub(OVERSCAN).min(count);
    let end = end.saturating_add(OVERSCAN).min(count);
    first..end.max(first)
}

impl Element for PageList {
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
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = (self.row_height * self.count as f32).into();
        style.flex_shrink = 0.;
        (window.request_layout(style, [], cx), ())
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
        let mask = window.content_mask().bounds;
        let range = rows_in(
            mask.top() - bounds.top(),
            mask.bottom() - bounds.top(),
            self.row_height,
            self.count,
        );
        let mut rows = (self.render)(range.clone(), window, cx);
        let available = size(
            AvailableSpace::Definite(bounds.size.width),
            AvailableSpace::Definite(self.row_height),
        );
        for (row, index) in rows.iter_mut().zip(range) {
            row.layout_as_root(available, window, cx);
            let origin = bounds.origin + point(px(0.), self.row_height * index as f32);
            row.prepaint_at(origin, window, cx);
        }
        rows
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _layout: &mut (),
        rows: &mut Vec<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for row in rows {
            row.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_in_covers_the_clip_with_overscan() {
        let row = px(48.);
        // No topo, a lista abaixo do cabeçalho.
        assert_eq!(rows_in(px(-480.), px(240.), row, 10_000), 0..7);
        // No meio da lista.
        assert_eq!(rows_in(px(4800.), px(5600.), row, 10_000), 98..119);
        // No fim, sem passar do total.
        assert_eq!(
            rows_in(px(479_200.), px(480_100.), row, 10_000),
            9981..10_000
        );
        // Lista inteira abaixo do recorte: só a folga.
        assert_eq!(rows_in(px(-900.), px(-100.), row, 10_000), 0..2);
        // Lista inteira acima do recorte, e lista vazia.
        assert_eq!(rows_in(px(2000.), px(2800.), row, 3), 3..3);
        assert_eq!(rows_in(px(0.), px(800.), row, 0), 0..0);
    }
}
