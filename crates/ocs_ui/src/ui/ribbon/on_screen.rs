//! Posiciona um menu suspenso da faixa de opções sem deixá-lo sair da janela.
//!
//! O menu abre alinhado ao seu botão; se não couber até a borda, ele recua para
//! dentro da tela. Antes, um painel recolhido perto da borda direita (o
//! "Inserir fios/números de fio" da Elétrica, em 1600 px) abria cortado e as
//! últimas ferramentas ficavam inacessíveis.
use crate::ui::message::Message;
use iced::advanced::widget::{self, Tree};
use iced::advanced::{layout, mouse, overlay, renderer, Layout, Shell};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};

/// `panel` abaixo de `top`, a `h_pad` da borda esquerda (ou da direita, com
/// `align_right`), deslocado o necessário para caber inteiro na largura.
pub(super) fn place<'a>(panel: Element<'a, Message>, align_right: bool, h_pad: f32, top: f32) -> Element<'a, Message> {
    Element::new(OnScreen { panel, align_right, h_pad, top })
}

struct OnScreen<'a> {
    panel: Element<'a, Message>,
    align_right: bool,
    h_pad: f32,
    top: f32,
}

/// A posição x do painel de largura `w` numa área de largura `max_w`.
fn x_of(align_right: bool, h_pad: f32, w: f32, max_w: f32) -> f32 {
    let x = if align_right { max_w - h_pad - w } else { h_pad };
    x.min(max_w - w).max(0.0)
}

impl widget::Widget<Message, Theme, Renderer> for OnScreen<'_> {
    fn tag(&self) -> widget::tree::Tag {
        self.panel.as_widget().tag()
    }
    fn state(&self) -> widget::tree::State {
        self.panel.as_widget().state()
    }
    fn diff(&mut self, tree: &mut Tree) {
        self.panel.as_widget_mut().diff(tree);
    }
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }
    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let area = limits.max();
        let room = Size::new(area.width, (area.height - self.top).max(0.0));
        let child = self.panel.as_widget_mut().layout(tree, renderer, &layout::Limits::new(Size::ZERO, room));
        let x = x_of(self.align_right, self.h_pad, child.size().width, area.width);
        layout::Node::with_children(area, vec![child.move_to(Point::new(x, self.top))])
    }
    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style,
            layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        if let Some(child) = layout.children().next() {
            self.panel.as_widget().draw(tree, renderer, theme, style, child, cursor, viewport);
        }
    }
    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn widget::Operation) {
        if let Some(child) = layout.children().next() {
            self.panel.as_widget_mut().operate(tree, child, renderer, operation);
        }
    }
    fn update(&mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor,
              renderer: &Renderer, shell: &mut Shell<'_, Message>, viewport: &Rectangle) {
        if let Some(child) = layout.children().next() {
            self.panel.as_widget_mut().update(tree, event, child, cursor, renderer, shell, viewport);
        }
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor,
                         viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        layout.children().next().map_or(mouse::Interaction::None, |child| {
            self.panel.as_widget().mouse_interaction(tree, child, cursor, viewport, renderer)
        })
    }
    fn overlay<'b>(&'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer,
                   viewport: &Rectangle, translation: Vector) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let child = layout.children().next()?;
        self.panel.as_widget_mut().overlay(tree, child, renderer, viewport, translation)
    }
}

#[cfg(test)]
mod tests {
    use super::x_of;

    #[test]
    fn a_panel_too_wide_for_its_place_moves_back_into_the_window() {
        // Cabe: fica alinhado ao botão.
        assert_eq!(x_of(false, 100.0, 300.0, 1600.0), 100.0);
        // Passaria da borda direita: recua até caber.
        assert_eq!(x_of(false, 1060.0, 800.0, 1600.0), 800.0);
        // Alinhado à direita e largo demais: não passa da borda esquerda.
        assert_eq!(x_of(true, 50.0, 1700.0, 1600.0), 0.0);
        assert_eq!(x_of(true, 40.0, 200.0, 1600.0), 1360.0);
    }
}
