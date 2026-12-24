//! O request como código, em onze jeitos.
use super::{Conduit, envios::Trabalho, escrita::Folha};
use crate::nucleo::codigo_gerado::{Linguagem, gerar};
use base::{
    icones::Icone,
    moldura::{ComMoldura, Dialogo},
    pecas::{self, Botao, Janela, TomDoRecado, escrever, rodape},
    tema::{cores, media, normal},
};
use egui::{Context, CursorIcon, Id, Rect, Sense, Stroke, vec2};

struct Codigo {
    trabalho: Trabalho,
    lingua: Linguagem,
    /// Com os valores no lugar das variáveis secretas.
    segredos: bool,
    pronto: Option<(Linguagem, bool, String)>,
}

pub fn abrir(app: &mut Conduit) {
    let Some((id, nome, r)) = app.editor_atual().map(|e| (e.id.clone(), e.nome.clone(), e.request.clone())) else {
        app.dizer(TomDoRecado::Aviso, "Abra um request para gerar o código dele.");
        return;
    };
    let Some(trabalho) = app.trabalho(&id, &nome, &r) else { return };
    let lingua = Linguagem::TODAS.into_iter().find(|l| l.nome() == app.ajustes.linguagem).unwrap_or(Linguagem::Curl);
    app.mostrar(Codigo { trabalho, lingua, segredos: false, pronto: None });
}

impl Dialogo<Conduit> for Codigo {
    fn ver(&mut self, app: &mut Conduit, ctx: &Context) -> bool {
        let c = cores();
        if self.pronto.as_ref().is_none_or(|p| (p.0, p.1) != (self.lingua, self.segredos)) {
            let t = gerar(self.lingua, &self.trabalho.preparar(!self.segredos));
            self.pronto = Some((self.lingua, self.segredos, t));
        }
        let texto = self.pronto.as_ref().map(|p| p.2.clone()).unwrap_or_default();
        let tela = ctx.content_rect().size();
        let alto = (tela.y - 230.).clamp(240., 460.);
        let (fechar, saiu) = Janela::nova("codigo", "Código").icone(Icone::ArquivoCodigo, c.marca).largura((tela.x - 60.).clamp(520., 860.)).ver(ctx, |ui| {
            let (tudo, _) = ui.allocate_exact_size(vec2(ui.available_width(), alto), Sense::hover());
            for (i, l) in Linguagem::TODAS.into_iter().enumerate() {
                let r = Rect::from_min_size(tudo.min + vec2(0., i as f32 * 32.), vec2(200., 30.));
                let resp = ui.interact(r, Id::unique(("lingua", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                let esta = l == self.lingua;
                resp.widget_info(|| egui::WidgetInfo::selected(egui::accesskit::Role::ListItem, true, esta, l.nome()));
                if esta || resp.hovered() {
                    ui.painter().rect_filled(r, 8, if esta { c.escolhido } else { c.realce });
                }
                escrever(ui.painter(), r.shrink2(vec2(11., 0.)), l.nome(), if esta { media(13.) } else { normal(13.) }, if esta { c.texto } else { c.suave });
                if resp.clicked() {
                    self.lingua = l;
                    app.ajustes.linguagem = l.nome().into();
                }
            }
            let folha = tudo.with_min_x(tudo.left() + 212.);
            ui.painter().rect(folha, 10, c.fundo, Stroke::new(1., c.linha), egui::StrokeKind::Inside);
            Folha { lingua: self.lingua.cores(), quebrar: false, nome: "Código gerado", ..Default::default() }.ler(ui, Id::unique(("codigo", self.lingua.nome())), folha.shrink(1.), &texto);
            rodape(ui, |ui| {
                if Botao::novo("Copiar").icone(Icone::Copiar).principal().ver(ui).clicked() {
                    app.copiar(&texto, "Código copiado.");
                }
                let saiu = Botao::novo("Fechar").leve().ver(ui).clicked();
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    if pecas::caixa(ui, self.segredos, "Com os segredos à mostra", "").clicked() {
                        self.segredos = !self.segredos;
                    }
                });
                saiu
            })
        });
        !(fechar || saiu)
    }
}
