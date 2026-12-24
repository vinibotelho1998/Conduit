//! O histórico na lateral: procura, filtra e abre qualquer envio de antes.
use super::{Conduit, abas::cor_do_metodo, abas::metodo_curto, chegou::tempo, resposta::tom_do_status};
use crate::nucleo::historico::Historico;
use base::{
    cor::com_alfa,
    icones::Icone,
    moldura::{ComMoldura, Pergunta},
    pecas::{self, Botao, Campo, Corte, Item, TomDoRecado, escrever, menu_de_contexto, vazio},
    tarefas::Vez,
    tema::{cores, media, mono, mono_forte, normal},
    texto::{dia, hora},
};
use egui::{Align, CursorIcon, Id, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use std::collections::HashSet;

#[derive(Default)]
pub struct Lista {
    pub busca: String,
    so_erros: bool,
    pub mudou: bool,
    vistos: Option<(String, bool, usize, HashSet<String>)>,
    linhas: Vec<Linha>,
    alturas: Vec<f32>,
    /// Quem tem o texto no corpo, achado em segundo plano.
    no_corpo: HashSet<String>,
    procurando: bool,
    vez: Vez,
}

enum Linha {
    Dia(String),
    Envio(usize),
}

/// Só o fim do endereço interessa numa lista estreita.
pub fn endereco_curto(url: &str) -> &str {
    let sem = url.split_once("://").map_or(url, |(_, r)| r);
    sem.find('/').map_or(sem, |i| if sem.len() > i + 1 { &sem[i..] } else { sem })
}

impl Conduit {
    fn montar_historico(&mut self) {
        let Some(w) = &self.ws else { return };
        let h = &mut self.historico;
        let chave = (h.busca.clone(), h.so_erros, w.historico.lista.len(), h.no_corpo.clone());
        if !h.mudou && h.vistos.as_ref() == Some(&chave) {
            return;
        }
        h.mudou = false;
        h.linhas.clear();
        let mut atual = String::new();
        for (i, r) in w.historico.lista.iter().enumerate() {
            let erro = !r.ok || r.status >= 400;
            if (h.so_erros && !erro) || !(h.busca.trim().is_empty() || r.tem(&h.busca) || h.no_corpo.contains(&r.id)) {
                continue;
            }
            let d = dia(r.quando / 1000);
            if d != atual {
                h.linhas.push(Linha::Dia(d.clone()));
                atual = d;
            }
            h.linhas.push(Linha::Envio(i));
        }
        h.alturas = h.linhas.iter().map(|l| if matches!(l, Linha::Dia(_)) { 30. } else { 44. }).collect();
        h.vistos = Some(chave);
    }

    fn procurar_nos_corpos(&mut self) {
        let Some(w) = &self.ws else { return };
        let (pasta, q) = (w.w.pasta.clone(), self.historico.busca.clone());
        let senha = self.historico.vez.nova();
        let s = senha.clone();
        self.historico.procurando = true;
        self.tarefas.fazer(
            move || Historico::procurar_no_corpo(&pasta, &q, &|| !s.vale()),
            move |a, v| {
                if senha.vale() {
                    a.historico.procurando = false;
                    if v.is_empty() {
                        a.dizer(TomDoRecado::Info, "Nenhum corpo guardado tem este texto.");
                    }
                    a.historico.no_corpo = v.into_iter().collect();
                }
            },
        );
    }

    pub fn ver_historico(&mut self, ui: &mut Ui, onde: Rect) {
        let c = cores();
        let mut corte = Corte(onde);
        let topo = corte.topo(34., 6.);
        pecas::do_fim(ui, topo, |ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            let b = Botao::so_icone(Icone::OpcoesEmPe, "Mais do histórico").leve().altura(30.).ver(ui);
            pecas::menu_do_botao(&b, 230., |m| {
                if m.com(Item::novo(Icone::Alerta, "Só os que deram erro").marcado(self.historico.so_erros)) {
                    self.historico.so_erros = !self.historico.so_erros;
                }
                m.separar();
                if m.com(Item::novo(Icone::Lixeira, "Limpar o histórico").perigo()) {
                    self.mostrar(Pergunta::nova("Limpar o histórico", "Todos os envios guardados deste workspace são apagados do disco. Não dá para desfazer.", "Limpar").perigo().sim(|a: &mut Self, _| {
                        if let Some(Err(e)) = a.ws.as_mut().map(|w| w.historico.limpar()) {
                            a.dizer_erro("Não consegui limpar", &format!("{e:#}"));
                        }
                        a.historico.mudou = true;
                    }));
                }
            });
            let largura = ui.available_width();
            let r = Campo::busca(&mut self.historico.busca, "Procurar envio").limpavel().altura(32.).largura(largura).id(Id::unique("busca do histórico")).ver(ui);
            if r.changed() {
                self.historico.vez.cancelar();
                self.historico.procurando = false;
                self.historico.no_corpo.clear();
            }
        });
        if !self.historico.busca.trim().is_empty() {
            pecas::em_fila(ui, corte.topo(28., 4.), |ui| {
                if self.historico.procurando {
                    pecas::girando(ui, 14.);
                    pecas::linha(ui, "Lendo os corpos guardados", normal(12.5), c.suave);
                } else if Botao::novo("Procurar também dentro dos corpos").leve().pequeno().icone(Icone::ArquivoTexto).ver(ui).clicked() {
                    self.procurar_nos_corpos();
                }
            });
        }
        self.montar_historico();
        let Some(w) = &self.ws else { return };
        if self.historico.linhas.is_empty() {
            let (nome, texto) = if w.historico.lista.is_empty() { ("Nada enviado ainda", "Cada envio fica guardado aqui, com o que foi e o que voltou.") } else { ("Nada encontrado", "Nenhum envio combina com a busca.") };
            pecas::dentro(ui, corte.0, |ui| vazio(ui, Icone::Historico, nome, texto, |_| {}));
            return;
        }
        let (mut abrir, mut apagar, mut copiou) = (None, None, None);
        let atual = self.aba().and_then(|a| if let super::abas::Conteudo::Envio(e) = &a.c { Some(e.id.clone()) } else { None });
        let h = &self.historico;
        let mut u = ui.new_child(UiBuilder::new().max_rect(corte.0).layout(Layout::top_down(Align::Min)));
        pecas::linhas_de(&mut u, "historico", &h.alturas, None, |ui, l, r| match &h.linhas[l] {
            Linha::Dia(d) => {
                escrever(ui.painter(), r.shrink2(vec2(8., 0.)).with_min_y(r.top() + 8.), d, media(12.), c.apagado);
            }
            Linha::Envio(i) => {
                let x = &w.historico.lista[*i];
                let guardado = w.historico.tem_corpo(x);
                let resp = ui.interact(r, Id::unique(("envio", &x.id)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::ListItem, true, format!("{} {}, {}", x.nome, x.metodo, if x.ok { x.status.to_string() } else { "erro".into() }).trim().to_owned()));
                let caixa = r.shrink2(vec2(0., 1.));
                if atual.as_ref() == Some(&x.id) {
                    ui.painter().rect_filled(caixa, 9, c.escolhido);
                } else if resp.hovered() {
                    ui.painter().rect_filled(caixa, 9, com_alfa(c.texto, 0.05));
                }
                let tom = if x.ok { tom_do_status(x.status) } else { c.ruim };
                let status = if x.ok { x.status.to_string() } else { "erro".into() };
                let em_cima = Rect::from_min_max(pos2(r.left() + 10., r.top() + 5.), pos2(r.right() - 10., r.top() + 23.));
                let fim = pecas::escrever_fim(ui.painter(), em_cima, &status, mono_forte(12.), tom.texto);
                let m = escrever(ui.painter(), em_cima, metodo_curto(&x.metodo), mono_forte(10.5), cor_do_metodo(&x.metodo));
                let nome = if x.nome.is_empty() { endereco_curto(&x.url) } else { &x.nome };
                escrever(ui.painter(), em_cima.with_min_x(m + 7.).with_max_x(fim - 8.), nome, normal(13.), if guardado { c.texto } else { c.suave });
                let baixo = em_cima.translate(vec2(0., 17.));
                let t = format!("{}  {}", hora(x.quando / 1000), tempo(x.ms as f64));
                let fim = pecas::escrever_fim(ui.painter(), baixo, &t, normal(11.5), c.apagado);
                escrever(ui.painter(), baixo.with_max_x(fim - 8.), if x.erro.is_empty() { endereco_curto(&x.url) } else { &x.erro }, mono(11.), c.apagado);
                if resp.clicked() {
                    abrir = Some(x.id.clone());
                }
                menu_de_contexto(&resp, |m| {
                    if m.com(Item::novo(Icone::Olho, "Ver o envio").desligado_se((!guardado).then_some("O corpo já saiu do disco"))) {
                        abrir = Some(x.id.clone());
                    }
                    if m.item(Icone::Copiar, "Copiar o endereço") {
                        copiou = Some(x.url.clone());
                    }
                    m.separar();
                    if m.com(Item::novo(Icone::Lixeira, "Apagar este").perigo()) {
                        apagar = Some(x.id.clone());
                    }
                });
                if !guardado {
                    pecas::dica(resp, "Só o resumo deste envio está guardado. O corpo já saiu do disco.", None);
                }
            }
        });
        if let Some(u) = copiou {
            self.copiar(&u, "Endereço copiado.");
        }
        if let Some(i) = abrir {
            self.abrir_envio(&i);
        }
        if let Some(i) = apagar {
            if let Some(Err(e)) = self.ws.as_mut().map(|w| w.historico.apagar(&i)) {
                self.dizer_erro("Não consegui apagar", &format!("{e:#}"));
            }
            self.historico.mudou = true;
        }
    }
}
