//! O grid virtualizado que rola com a página: itens de mesmo tamanho que
//! quebram linha na largura que houver, montando só as linhas que caem no
//! recorte do ancestral que rola, mais a folga (o par em colunas da
//! [`super::page_list`]). A célula estica para encher a largura: as
//! colunas saem da largura mínima, e cada célula mede `(largura −
//! vãos)/colunas` (nunca menos que a mínima), com a altura acompanhando
//! o esticado — sem sobra vazia à direita.

use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, Pixels, Size, Style, Window, point, px, relative, size,
};

use super::page_list::rows_in;

type RenderItem = Box<dyn FnMut(usize, Pixels, &mut Window, &mut App) -> AnyElement>;

/// O grid de `count` itens.
pub(super) struct PageGrid {
    id: ElementId,
    count: usize,
    item: Size<Pixels>,
    gap: Pixels,
    render: RenderItem,
}

/// Monta um [`PageGrid`]; `render` recebe os índices à vista com a largura
/// efetiva da célula (o esticado da largura medida).
pub(super) fn page_grid(
    id: impl Into<ElementId>,
    count: usize,
    item: Size<Pixels>,
    gap: Pixels,
    render: impl FnMut(usize, Pixels, &mut Window, &mut App) -> AnyElement + 'static,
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

/// A célula esticada na largura medida: as colunas saem da largura mínima
/// ([`columns`]) e a célula enche `(largura − vãos)/colunas` (o mínimo é a
/// largura do item); a altura acompanha o esticado, sem encolher o texto.
fn stretched(width: Pixels, item: Size<Pixels>, gap: Pixels) -> (usize, Size<Pixels>) {
    let columns = columns(width, item.width, gap).max(1);
    let distributed = (f32::from(width) - f32::from(gap) * (columns - 1) as f32) / columns as f32;
    let cell_width = distributed.max(f32::from(item.width));
    let cell_height = f32::from(item.height) + (cell_width - f32::from(item.width));
    (columns, size(px(cell_width), px(cell_height)))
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
            let (columns, cell) = stretched(width, item, gap);
            size(width, height(count, columns, cell.height, gap))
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
        let (columns, cell) = stretched(bounds.size.width, self.item, self.gap);
        let pitch = point(cell.width + self.gap, cell.height + self.gap);
        let mask = window.content_mask().bounds;
        let rows = rows_in(
            mask.top() - bounds.top(),
            mask.bottom() - bounds.top(),
            pitch.y,
            self.count.div_ceil(columns),
        );
        let available = size(
            AvailableSpace::Definite(cell.width),
            AvailableSpace::Definite(cell.height),
        );
        let visible = rows.start * columns..(rows.end * columns).min(self.count);
        visible
            .map(|index| {
                let mut element = (self.render)(index, cell.width, window, cx);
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

    #[test]
    fn stretched_cells_fill_the_row() {
        // 4 colunas de 212 com 16 de vão em 1000: a célula estica para
        // 238 e a altura acompanha (286 + 26).
        let (columns, cell) = stretched(px(1000.), size(px(212.), px(286.)), px(16.));
        assert_eq!(columns, 4);
        assert_eq!(cell, size(px(238.), px(312.)));
        // Abaixo da mínima, uma coluna sem encolher.
        let (columns, cell) = stretched(px(100.), size(px(212.), px(286.)), px(16.));
        assert_eq!(columns, 1);
        assert_eq!(cell, size(px(212.), px(286.)));
    }
}
