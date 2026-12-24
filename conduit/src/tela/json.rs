//! O JSON em árvore: recolhe, procura, mostra o caminho e faz algo com cada valor. Só as linhas à
//! vista são desenhadas, então o tamanho não pesa.
use crate::nucleo::json::{Json, Tipo};
use base::{
    codigo::Classe,
    cor::com_alfa,
    icones::{self, Icone},
    pecas::{self, Item, escrever, menu_de_contexto},
    tema::{cores, mono, mono_forte, normal},
};
use egui::{Color32, CursorIcon, Id, Key, Rect, Sense, Ui, pos2, vec2};
use std::collections::HashSet;

/// O que se pediu com um valor.
#[derive(Clone, Debug, PartialEq)]
pub enum Acao {
    Copiar(String),
    Guardar { caminho: String, nome: String },
    Conferir { caminho: String, valor: String },
    Abrir(String),
    Ver { caminho: String, valor: String },
}

#[derive(Default)]
pub struct Vista {
    /// Nós recolhidos, ou os abertos quando `tudo_fechado`.
    fechados: HashSet<usize>,
    pub escolhido: Option<usize>,
    visiveis: Vec<u32>,
    feito: bool,
    ir: bool,
}

/// Acima disto a árvore já nasce recolhida depois do segundo nível.
const MUITOS: usize = 3000;
const ALTA: f32 = 23.;

pub fn cor_do_tipo(t: Tipo) -> Color32 {
    match t {
        Tipo::Texto => Classe::Texto.cor(),
        Tipo::Numero => Classe::Numero.cor(),
        Tipo::Logico | Tipo::Nulo => Classe::Palavra.cor(),
        Tipo::Variavel => cores().marca.texto,
        Tipo::Objeto | Tipo::Lista => cores().apagado,
    }
}

impl Vista {
    pub fn nova(j: &Json) -> Self {
        let mut v = Self::default();
        if j.nos.len() > MUITOS {
            v.fechados = j.nos.iter().enumerate().filter(|(_, n)| n.filhos > 0 && n.nivel >= if j.nos.len() > 200_000 { 1 } else { 2 }).map(|(i, _)| i).collect();
        }
        v
    }

    fn refazer(&mut self, j: &Json) {
        self.visiveis.clear();
        // A raiz não aparece quando tem algo dentro: ela só empurraria tudo para o lado.
        let mut i = usize::from(j.nos.first().is_some_and(|n| n.filhos > 0));
        while let Some(n) = j.nos.get(i) {
            self.visiveis.push(i as u32);
            i = if self.fechados.contains(&i) { n.fim } else { i + 1 };
        }
        self.feito = true;
    }

    pub fn tudo(&mut self, j: &Json, abrir: bool) {
        self.fechados = if abrir { HashSet::new() } else { j.nos.iter().enumerate().filter(|(_, n)| n.filhos > 0 && n.pai != usize::MAX).map(|(i, _)| i).collect() };
        self.feito = false;
    }

    /// Abre o que estiver em volta e rola até ele.
    pub fn mostrar(&mut self, j: &Json, no: usize) {
        let mut i = j.nos[no].pai;
        while let Some(n) = j.nos.get(i) {
            self.fechados.remove(&i);
            i = n.pai;
        }
        self.escolhido = Some(no);
        self.feito = false;
        self.ir = true;
    }

    pub fn ver(&mut self, ui: &mut Ui, id: Id, onde: Rect, j: &Json, achados: &[usize], edita: bool) -> Option<Acao> {
        if !self.feito {
            self.refazer(j);
        }
        let c = cores();
        let mut acao = None;
        let mut virar = None;
        let foco = ui.memory(|m| m.has_focus(id));
        let mut u = ui.new_child(egui::UiBuilder::new().max_rect(onde).layout(egui::Layout::top_down(egui::Align::Min)));
        u.set_clip_rect(ui.clip_rect().intersect(onde));
        let alvo = std::mem::take(&mut self.ir).then(|| self.escolhido.and_then(|e| self.visiveis.binary_search(&(e as u32)).ok())).flatten();
        let base = j.nos.first().map_or(0, |n| u16::from(n.filhos > 0));
        let achados: HashSet<usize> = achados.iter().copied().collect();
        let (visiveis, fechados) = (&self.visiveis, &self.fechados);
        let mut escolhido = self.escolhido;
        pecas::linhas(&mut u, id, ALTA, visiveis.len(), alvo, |ui, l, r| {
            let i = visiveis[l] as usize;
            let n = &j.nos[i];
            let dentro = r.left() + 10. + f32::from(n.nivel - base) * 16.;
            let resp = ui.interact(r, id.with(("no", i)), Sense::click()).on_hover_cursor(CursorIcon::Default);
            let valor = j.trecho(&n.valor);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::TreeItem, true, format!("{} {}", j.chave(i).unwrap_or_else(|| n.lugar.to_string()), valor.chars().take(60).collect::<String>())));
            let p = ui.painter();
            let este = escolhido == Some(i);
            if este {
                p.rect_filled(r.shrink2(vec2(4., 0.5)), 6, if foco { c.escolhido } else { c.realce });
            } else if resp.hovered() {
                p.rect_filled(r.shrink2(vec2(4., 0.5)), 6, com_alfa(c.realce, 0.6));
            }
            for k in 1..=(n.nivel - base) {
                let x = r.left() + 17. + f32::from(k - 1) * 16.;
                p.vline(x, r.y_range(), egui::Stroke::new(1., com_alfa(c.linha, 0.8)));
            }
            let seta = Rect::from_min_size(pos2(dentro, r.top()), vec2(16., ALTA));
            let recolhido = fechados.contains(&i);
            if n.filhos > 0 {
                icones::pintar(p, seta, if recolhido { Icone::SetaDireita } else { Icone::SetaBaixo }, 11., c.apagado);
            }
            let mut x = Rect::from_min_max(pos2(dentro + 18., r.top()), pos2(r.right() - 8., r.bottom()));
            let (nome, cor) = match &n.chave {
                Some(_) => (j.chave(i).unwrap_or_default(), c.texto),
                None if n.pai == usize::MAX => (String::new(), c.texto),
                None => (n.lugar.to_string(), c.apagado),
            };
            if !nome.is_empty() {
                let fim = escrever(p, x.with_max_x(x.left() + x.width() * 0.6), &nome.replace('\n', "⏎"), if n.chave.is_some() { mono(12.5) } else { mono(12.) }, cor);
                x.min.x = escrever(p, x.with_min_x(fim), ":", mono(12.5), c.apagado) + 8.;
            }
            match n.tipo {
                Tipo::Objeto | Tipo::Lista => {
                    let t = match (n.tipo, n.filhos) {
                        (Tipo::Objeto, 0) => "{}".to_owned(),
                        (_, 0) => "[]".to_owned(),
                        (Tipo::Objeto, _) if recolhido => {
                            // Recolhido, mostra um pouco do que tem dentro.
                            j.filhos(i).take(4).map(|f| if j.nos[f].filhos == 0 && j.nos[f].valor.len() < 60 { format!("{}: {}", j.chave(f).unwrap_or_default(), j.trecho(&j.nos[f].valor)) } else { format!("{}: …", j.chave(f).unwrap_or_default()) }).collect::<Vec<_>>().join(", ")
                        }
                        (Tipo::Objeto, q) => base::texto::plural(q, "campo", "campos"),
                        (_, q) => base::texto::plural(q, "item", "itens"),
                    };
                    escrever(p, x, &t, normal(12.), c.apagado);
                }
                _ => {
                    // Numa linha só cabe pouco, então não desenha megabytes de uma vez.
                    let t: String = valor.chars().take(600).collect();
                    escrever(p, x, &t, mono(12.5), cor_do_tipo(n.tipo));
                }
            }
            if achados.contains(&i) {
                p.rect_filled(Rect::from_min_size(pos2(r.left() + 4., r.top() + 3.), vec2(3., ALTA - 6.)), 2, c.aviso.cor);
            }
            if resp.clicked() || resp.secondary_clicked() {
                escolhido = Some(i);
                ui.memory_mut(|m| m.request_focus(id));
            }
            let na_seta = resp.interact_pointer_pos().is_some_and(|m| m.x < dentro + 18. + 200.);
            if n.filhos > 0 && resp.clicked() && na_seta {
                virar = Some(i);
            } else if n.filhos == 0 && resp.double_clicked() {
                acao = Some(Acao::Ver { caminho: j.caminho(i), valor: j.valor(i) });
            }
            menu_de_contexto(&resp, |m| {
                if m.com(Item::novo(Icone::Copiar, "Copiar o valor").atalho("Ctrl+C")) {
                    acao = Some(Acao::Copiar(if n.filhos > 0 { j.escrever(i, true) } else { j.valor(i) }));
                }
                if m.item(None, "Copiar o caminho") {
                    acao = Some(Acao::Copiar(j.caminho(i)));
                }
                if n.chave.is_some() && m.item(None, "Copiar o nome") {
                    acao = Some(Acao::Copiar(j.chave(i).unwrap_or_default()));
                }
                let v = j.valor(i);
                if (v.starts_with("http://") || v.starts_with("https://")) && m.item(Icone::Externo, "Abrir como request") {
                    acao = Some(Acao::Abrir(v.clone()));
                }
                if n.filhos == 0 && m.item(Icone::Olho, "Ver inteiro") {
                    acao = Some(Acao::Ver { caminho: j.caminho(i), valor: v.clone() });
                }
                if edita {
                    m.separar();
                    if m.item(Icone::Gaveta, "Guardar numa variável a cada envio") {
                        acao = Some(Acao::Guardar { caminho: j.caminho(i), nome: j.chave(i).unwrap_or_else(|| "valor".into()) });
                    }
                    if n.filhos == 0 && m.item(Icone::Certo, "Conferir se vem sempre assim") {
                        acao = Some(Acao::Conferir { caminho: j.caminho(i), valor: v });
                    }
                }
                if n.filhos > 0 {
                    m.separar();
                    if m.item(None, if recolhido { "Abrir" } else { "Recolher" }) {
                        virar = Some(i);
                    }
                }
            });
        });
        self.escolhido = escolhido;
        self.teclado(ui, id, j, &mut acao, &mut virar);
        if let Some(i) = virar {
            if !self.fechados.remove(&i) {
                self.fechados.insert(i);
            }
            self.feito = false;
        }
        acao
    }

    fn teclado(&mut self, ui: &Ui, id: Id, j: &Json, acao: &mut Option<Acao>, virar: &mut Option<usize>) {
        ui.memory_mut(|m| if m.has_focus(id) { m.set_focus_lock_filter(id, egui::EventFilter { tab: false, horizontal_arrows: true, vertical_arrows: true, escape: false }) });
        // A lista não é uma peça do egui, então o foco dela precisa ser renovado a cada quadro.
        ui.interact(Rect::NOTHING, id, Sense::focusable_noninteractive());
        if !ui.memory(|m| m.has_focus(id)) {
            return;
        }
        let Some(e) = self.escolhido else { return };
        let Ok(l) = self.visiveis.binary_search(&(e as u32)) else { return };
        let (cima, baixo, abre, fecha, copia) = ui.input(|i| (i.key_pressed(Key::ArrowUp), i.key_pressed(Key::ArrowDown), i.key_pressed(Key::ArrowRight), i.key_pressed(Key::ArrowLeft), i.events.iter().any(|e| matches!(e, egui::Event::Copy))));
        let fechado = self.fechados.contains(&e);
        let n = &j.nos[e];
        if cima && l > 0 {
            self.escolhido = Some(self.visiveis[l - 1] as usize);
            self.ir = true;
        }
        if baixo && l + 1 < self.visiveis.len() {
            self.escolhido = Some(self.visiveis[l + 1] as usize);
            self.ir = true;
        }
        if (abre && fechado) || (fecha && !fechado && n.filhos > 0) {
            *virar = Some(e);
        } else if fecha && self.visiveis.binary_search(&(n.pai as u32)).is_ok() {
            self.escolhido = Some(n.pai);
            self.ir = true;
        }
        if copia {
            *acao = Some(Acao::Copiar(if n.filhos > 0 { j.escrever(e, true) } else { j.valor(e) }));
        }
        if self.ir {
            ui.ctx().request_repaint();
        }
    }

    /// Onde o escolhido está, partido em pedaços que dá para clicar.
    pub fn trilha(&mut self, ui: &mut Ui, onde: Rect, j: &Json) -> Option<Acao> {
        let c = cores();
        let e = self.escolhido.filter(|e| *e < j.nos.len())?;
        let mut v = vec![e];
        while let Some(n) = j.nos.get(*v.last().unwrap()).filter(|n| n.pai != usize::MAX) {
            v.push(n.pai);
        }
        v.reverse();
        let mut x = onde.left();
        let mut ir = None;
        for (k, i) in v.iter().enumerate().skip(1) {
            let nome = j.chave(*i).unwrap_or_else(|| format!("[{}]", j.nos[*i].lugar));
            let ultimo = k + 1 == v.len();
            let g = pecas::cortado(ui.painter(), &nome, if ultimo { mono_forte(12.) } else { mono(12.) }, if ultimo { c.texto } else { c.suave }, 180.);
            let r = Rect::from_min_size(pos2(x, onde.top()), vec2(g.size().x, onde.height()));
            if r.right() > onde.right() {
                break;
            }
            let resp = ui.interact(r, ui.scope_id().with(("trilha", k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.), g, c.texto);
            if resp.clicked() {
                ir = Some(*i);
            }
            x = r.right() + 4.;
            if !ultimo {
                icones::pintar(ui.painter(), Rect::from_min_size(pos2(x, onde.top()), vec2(9., onde.height())), Icone::SetaDireita, 9., c.apagado);
                x += 13.;
            }
        }
        if let Some(i) = ir {
            self.mostrar(j, i);
        }
        None
    }
}

/// Os nós que têm o texto no nome ou no valor. Começando com `$`, `.` ou `[`, é um caminho.
pub fn procurar(j: &Json, q: &str) -> Result<Vec<usize>, String> {
    if q.starts_with(['$', '.', '[']) {
        return j.buscar(q);
    }
    let q = q.to_lowercase();
    let tem = |t: &str| if t.is_ascii() && q.is_ascii() { t.as_bytes().windows(q.len()).any(|w| w.eq_ignore_ascii_case(q.as_bytes())) } else { t.to_lowercase().contains(&q) };
    Ok(j.nos.iter().enumerate().filter(|(_, n)| n.chave.as_ref().is_some_and(|k| tem(j.trecho(k))) || (n.filhos == 0 && !matches!(n.tipo, Tipo::Objeto | Tipo::Lista) && tem(j.trecho(&n.valor)))).map(|(i, _)| i).collect())
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn recolhe_mostra_e_procura() {
        let j = Json::ler(r#"{"a":{"b":[1,2,{"nome":"Ação"}]},"c":null}"#).unwrap();
        let mut v = Vista::nova(&j);
        v.refazer(&j);
        assert_eq!(v.visiveis.len(), j.nos.len() - 1);
        v.tudo(&j, false);
        v.refazer(&j);
        assert_eq!(v.visiveis.iter().map(|i| j.caminho(*i as usize)).collect::<Vec<_>>(), ["a", "c"]);
        let q = procurar(&j, "ação").unwrap();
        assert_eq!(j.caminho(q[0]), "a.b[2].nome");
        v.mostrar(&j, q[0]);
        v.refazer(&j);
        assert!(v.visiveis.contains(&(q[0] as u32)));
        assert_eq!(procurar(&j, "$.a.b[0]").unwrap().len(), 1);
        assert!(procurar(&j, "$.a[").is_err());
    }
}
