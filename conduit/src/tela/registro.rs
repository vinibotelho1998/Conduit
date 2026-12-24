//! O registro desta sessão: uma linha por envio, na ordem em que saíram, embaixo de tudo.
use super::{
    Conduit,
    abas::cor_do_metodo,
    chegou::{Chegou, tempo},
    resposta::{placar, tom_do_status},
};
use base::{
    cor::com_alfa,
    icones::Icone,
    pecas::{self, Botao, Corte, escrever, pintar_ilha},
    tema::{cores, media, mono, mono_forte, normal},
    texto::{hora, tamanho},
};
use egui::{Align, CursorIcon, Id, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};

#[derive(Default)]
pub struct Painel {
    pub aberto: bool,
    itens: Vec<Item>,
    ir: bool,
}

pub struct Item {
    id: String,
    quando: i64,
    metodo: String,
    url: String,
    status: u16,
    erro: String,
    ms: f64,
    bytes: u64,
    testes: Option<(String, bool)>,
}

impl Item {
    pub fn de(c: &Chegou) -> Self {
        Self {
            id: c.id.clone(),
            quando: c.quando,
            metodo: c.metodo.clone(),
            url: crate::nucleo::variaveis::esconder(&c.url, &c.segredos),
            status: c.status,
            erro: c.falha.as_ref().map(|f| f.motivo.clone()).unwrap_or_default(),
            ms: c.ms,
            bytes: c.bytes,
            testes: placar(c),
        }
    }
}

impl Painel {
    pub fn anotar(&mut self, i: Item) {
        self.itens.push(i);
        if self.itens.len() > 2000 {
            self.itens.drain(..500);
        }
        self.ir = true;
    }
    pub fn limpar(&mut self) {
        self.itens.clear();
    }
}

impl Conduit {
    pub fn ver_registro(&mut self, ui: &mut Ui, onde: Rect) {
        let c = cores();
        pintar_ilha(ui.painter(), onde);
        let mut corte = Corte(onde.shrink(1.));
        let topo = corte.topo(34., 0.).shrink2(vec2(12., 0.));
        escrever(ui.painter(), topo, "Registro desta sessão", media(13.), c.suave);
        pecas::do_fim(ui, topo, |ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            if Botao::so_icone(Icone::Fechar, "Fechar o registro").leve().altura(26.).ver(ui).clicked() {
                self.console.aberto = false;
            }
            if !self.console.itens.is_empty() && Botao::so_icone(Icone::Lixeira, "Limpar o registro").leve().altura(26.).ver(ui).clicked() {
                self.console.limpar();
            }
        });
        ui.painter().hline(corte.0.x_range(), corte.0.top(), egui::Stroke::new(1., c.linha));
        if self.console.itens.is_empty() {
            ui.painter().text(corte.0.center(), egui::Align2::CENTER_CENTER, "Cada envio aparece aqui, na ordem em que sair.", normal(13.), c.apagado);
            return;
        }
        let alvo = std::mem::take(&mut self.console.ir).then(|| self.console.itens.len() - 1);
        let mut abrir = None;
        let itens = &self.console.itens;
        let mut u = ui.new_child(UiBuilder::new().max_rect(corte.0.shrink2(vec2(0., 2.))).layout(Layout::top_down(Align::Min)));
        pecas::linhas(&mut u, "registro", 25., itens.len(), alvo, |ui, i, r| {
            let x = &itens[i];
            let resp = ui.interact(r, Id::unique(("registro", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::ListItem, true, format!("{} {}", x.metodo, x.url)));
            if resp.hovered() {
                ui.painter().rect_filled(r.shrink2(vec2(4., 0.)), 6, com_alfa(c.realce, 0.7));
            }
            let p = ui.painter();
            let y = |a: f32, b: f32| Rect::from_min_max(pos2(r.left() + a, r.top()), pos2(r.left() + b, r.bottom()));
            escrever(p, y(14., 80.), &hora(x.quando), mono(12.), c.apagado);
            escrever(p, y(68., 130.), &x.metodo, mono_forte(11.), cor_do_metodo(&x.metodo));
            let tom = if x.erro.is_empty() { tom_do_status(x.status) } else { c.ruim };
            escrever(p, y(130., 174.), &if x.erro.is_empty() { x.status.to_string() } else { "erro".into() }, mono_forte(12.), tom.texto);
            let mut fim = pecas::escrever_fim(p, r.shrink2(vec2(14., 0.)), &format!("{}   {}", tempo(x.ms), if x.bytes > 0 { tamanho(x.bytes) } else { String::new() }), mono(12.), c.suave);
            if let Some((t, certo)) = &x.testes {
                let l = pecas::largura_da_etiqueta(p, false, t, 160.);
                pecas::pintar_etiqueta(p, pos2(fim - l - 12., r.center().y), None, t, if *certo { c.bom } else { c.ruim }, 160.);
                fim -= l + 12.;
            }
            escrever(p, Rect::from_min_max(pos2(r.left() + 176., r.top()), pos2(fim - 14., r.bottom())), if x.erro.is_empty() { &x.url } else { &x.erro }, mono(12.), if x.erro.is_empty() { c.texto } else { c.ruim.texto });
            if resp.clicked() {
                abrir = Some(x.id.clone());
            }
        });
        if let Some(i) = abrir {
            self.abrir_envio(&i);
        }
    }
}
