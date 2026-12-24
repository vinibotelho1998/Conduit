//! Rodar uma pasta inteira: um request depois do outro, levando as variáveis de um para o próximo.
use super::{
    Conduit,
    abas::{Conteudo, cor_do_metodo, metodo_curto},
    chegou::{Chegou, tempo},
    editor::quantos_requests,
    envios::{Fim, Vivo},
    resposta::{Quadro, placar, tom_do_status},
};
use crate::nucleo::modelo::{No, Request};
use base::{
    cor::com_alfa,
    icones::{self, Icone},
    pecas::{self, Botao, Campo, Corte, escrever, escrever_fim, vazio},
    processo::Parar,
    tema::{cores, forte, media, mono_forte, normal},
};
use egui::{Align, CursorIcon, Id, Layout, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

enum Estado {
    Espera,
    Andando,
    Feito(Arc<Chegou>),
    Faltam(Vec<String>),
}

struct Item {
    id: String,
    nome: String,
    metodo: String,
    onde: String,
    ligado: bool,
    estado: Estado,
}

pub struct Tela {
    pub id: String,
    pub nome: String,
    pub parar: Parar,
    itens: Vec<Item>,
    rodando: bool,
    parar_no_erro: bool,
    vezes: String,
    pausa: String,
    volta: usize,
    /// Certos e errados somando todas as voltas.
    placar: (usize, usize),
    tempos: Vec<f64>,
    inicio: Option<Instant>,
    durou: Duration,
    escolhido: Option<usize>,
    quadro: Quadro,
}

impl Tela {
    /// Certos, errados, e se ainda está rodando.
    pub fn andamento(&self) -> (usize, usize, bool) {
        (self.placar.0, self.placar.1, self.rodando)
    }
}

fn juntar(n: &No, onde: &str, v: &mut Vec<Item>) {
    for f in n.itens() {
        match f.como_request() {
            Some(r) => v.push(Item { id: f.id.clone(), nome: f.nome.clone(), metodo: r.metodo.clone(), onde: onde.into(), ligado: true, estado: Estado::Espera }),
            None => juntar(f, &if onde.is_empty() { f.nome.clone() } else { format!("{onde} / {}", f.nome) }, v),
        }
    }
}

/// O que vai acontecer com um que já terminou.
fn certo(c: &Chegou) -> bool {
    if c.conferidas.is_empty() { c.certo() } else { c.falha.is_none() && c.conferidas.iter().all(|x| x.certo) }
}

impl Conduit {
    pub fn abrir_rodar(&mut self, id: &str) {
        if let Some(c) = self.abas.iter().find(|a| matches!(&a.c, Conteudo::Rodar(r) if r.id == id)).map(|a| a.chave) {
            self.atual = c;
            return;
        }
        let Some(n) = self.no(id) else { return };
        let mut itens = Vec::new();
        juntar(n, "", &mut itens);
        let nome = n.nome.clone();
        self.por_aba(Conteudo::Rodar(Box::new(Tela { id: id.into(), nome, parar: Parar::default(), itens, rodando: false, parar_no_erro: false, vezes: "1".into(), pausa: "0".into(), volta: 0, placar: (0, 0), tempos: vec![], inicio: None, durou: Duration::ZERO, escolhido: None, quadro: Quadro::default() })));
    }

    pub fn aba_atual_rodando(&self) -> Option<(usize, usize, bool)> {
        self.abas.iter().find(|a| a.chave == self.atual).and_then(|a| if let Conteudo::Rodar(t) = &a.c { Some(t.andamento()) } else { None })
    }

    fn rodar_de(&mut self, chave: u64) -> Option<&mut Tela> {
        self.abas.iter_mut().find(|a| a.chave == chave).and_then(|a| if let Conteudo::Rodar(t) = &mut a.c { Some(&mut **t) } else { None })
    }

    pub fn comecar_a_rodar(&mut self, chave: u64) {
        let Some(t) = self.rodar_de(chave).filter(|t| !t.rodando && t.itens.iter().any(|i| i.ligado)) else { return };
        t.parar = Parar::default();
        t.rodando = true;
        t.volta = 1;
        t.placar = (0, 0);
        t.tempos.clear();
        t.inicio = Some(Instant::now());
        t.itens.iter_mut().for_each(|i| i.estado = Estado::Espera);
        self.rodar_proximo(chave);
    }

    fn acabou_de_rodar(&mut self, chave: u64) {
        let avisar = self.ajustes.avisar && !self.ctx.input(|i| i.focused);
        if let Some(t) = self.rodar_de(chave) {
            t.rodando = false;
            t.durou = t.inicio.map(|i| i.elapsed()).unwrap_or_default();
            if avisar && t.durou.as_secs() >= 4 {
                base::sistema::avisar(&format!("{} terminou", t.nome), &format!("{} certos e {} errados", t.placar.0, t.placar.1), "");
            }
        }
    }

    fn rodar_proximo(&mut self, chave: u64) {
        let Some(t) = self.rodar_de(chave).filter(|t| t.rodando) else { return };
        let errou = t.itens.iter().any(|i| i.ligado && match &i.estado { Estado::Feito(c) => !certo(c), Estado::Faltam(_) => true, _ => false });
        if t.parar.pedido() || (t.parar_no_erro && errou) {
            return self.acabou_de_rodar(chave);
        }
        let Some(i) = t.itens.iter().position(|i| i.ligado && matches!(i.estado, Estado::Espera)) else {
            let vezes = t.vezes.trim().parse::<usize>().unwrap_or(1).clamp(1, 1000);
            if t.volta < vezes {
                t.volta += 1;
                t.itens.iter_mut().for_each(|i| i.estado = Estado::Espera);
                return self.rodar_proximo(chave);
            }
            return self.acabou_de_rodar(chave);
        };
        let pausa = if t.tempos.is_empty() { 0 } else { t.pausa.trim().parse::<u64>().unwrap_or(0).min(600_000) };
        t.itens[i].estado = Estado::Andando;
        let (id, nome, parar) = (t.itens[i].id.clone(), t.itens[i].nome.clone(), t.parar.clone());
        // O que está por salvar numa aba aberta é o que vale.
        let r: Option<Request> = self.abas.iter().find_map(|a| a.editor().filter(|e| e.id == id).map(|e| e.request.clone())).or_else(|| self.no(&id).and_then(No::como_request).cloned());
        let Some(trabalho) = r.and_then(|r| self.trabalho(&id, &nome, &r)) else {
            if let Some(t) = self.rodar_de(chave) {
                t.itens.remove(i);
            }
            return self.rodar_proximo(chave);
        };
        let ws = self.ws.as_ref().map(|w| w.w.id.clone());
        let assim_mesmo = self.ajustes.enviar_sem_valor;
        self.tarefas.fazer(
            move || {
                let ate = Instant::now() + Duration::from_millis(pausa);
                while Instant::now() < ate && !parar.pedido() {
                    std::thread::sleep(Duration::from_millis(20));
                }
                let mut v = Vivo::default();
                trabalho.rodar(assim_mesmo, &parar, &mut |e| v.contar(e))
            },
            move |a, fim| {
                if a.ws.as_ref().map(|w| w.w.id.clone()) != ws {
                    return;
                }
                if let Fim::Feito(f) = &fim {
                    a.receber(f);
                }
                if let Some(t) = a.rodar_de(chave) {
                    let ver = t.escolhido.is_none() || t.escolhido == Some(i);
                    if let Some(x) = t.itens.get_mut(i) {
                        x.estado = match fim {
                            Fim::Faltam(v) => Estado::Faltam(v),
                            Fim::Feito(f) => Estado::Feito(f.chegou),
                        };
                        let bom = matches!(&x.estado, Estado::Feito(c) if certo(c));
                        if bom { t.placar.0 += 1 } else { t.placar.1 += 1 }
                        if let Estado::Feito(c) = &x.estado {
                            t.tempos.push(c.ms);
                            if ver && t.escolhido.is_some() {
                                t.quadro.trocar(c.clone());
                            }
                        } else {
                            t.tempos.push(0.);
                        }
                    }
                }
                a.rodar_proximo(chave);
            },
        );
    }

    pub fn ver_rodar(&mut self, ui: &mut Ui, onde: Rect, chave: u64, t: &mut Tela) {
        let c = cores();
        let mut corte = Corte(onde);
        let topo = corte.topo(66., 0.).shrink2(vec2(16., 0.));
        let feitos = t.placar.0 + t.placar.1;
        pecas::do_fim(ui, topo, |ui| {
            if t.rodando {
                if Botao::novo("Parar").icone(Icone::Parar).ver(ui).clicked() {
                    t.parar.agora();
                }
            } else if Botao::novo(if feitos > 0 { "Rodar de novo" } else { "Rodar" }).icone(Icone::Tocar).principal().atalho("Ctrl+Enter").desligado_se((!t.itens.iter().any(|i| i.ligado)).then_some("Marque ao menos um")).ver(ui).clicked() {
                self.logo(move |a| a.comecar_a_rodar(chave));
            }
            let r = ui.available_rect_before_wrap();
            let q = Rect::from_min_size(pos2(r.left(), r.center().y - 17.), vec2(34., 34.));
            let ruim = t.placar.1 > 0;
            let tom = if feitos == 0 { c.marca } else if ruim { c.ruim } else { c.bom };
            ui.painter().rect_filled(q, 11, tom.fundo);
            icones::pintar(ui.painter(), q, if feitos == 0 || t.rodando { Icone::Tocar } else if ruim { Icone::Alerta } else { Icone::Certo }, 17., tom.texto);
            let x = Rect::from_min_max(pos2(q.right() + 12., r.center().y - 19.), pos2(r.right() - 8., r.center().y + 1.));
            escrever(ui.painter(), x, &t.nome, forte(16.), c.texto);
            let texto = if feitos == 0 {
                quantos_requests(t.itens.iter().filter(|i| i.ligado).count())
            } else {
                let mut o = t.tempos.clone();
                o.sort_by(f64::total_cmp);
                let durou = if t.rodando { t.inicio.map(|i| i.elapsed()).unwrap_or_default() } else { t.durou };
                format!("{} certos, {} errados, em {}. Metade respondeu em até {}", t.placar.0, t.placar.1, tempo(durou.as_millis() as f64), tempo(o.get(o.len() / 2).copied().unwrap_or(0.)))
            };
            escrever(ui.painter(), x.translate(vec2(0., 20.)), &texto, normal(12.5), c.suave);
        });
        if t.rodando {
            ui.ctx().request_repaint_after(Duration::from_millis(120));
        }
        let ajustes = corte.topo(42., 0.).shrink2(vec2(16., 4.));
        pecas::em_fila(ui, ajustes, |ui| {
            pecas::linha(ui, "Vezes", normal(13.), c.suave);
            Campo::novo(&mut t.vezes, "1").largura(56.).altura(28.).ligado(!t.rodando).ver(ui);
            ui.add_space(8.);
            pecas::linha(ui, "Pausa em ms", normal(13.), c.suave);
            Campo::novo(&mut t.pausa, "0").largura(70.).altura(28.).ligado(!t.rodando).ver(ui);
            ui.add_space(8.);
            if pecas::caixa(ui, t.parar_no_erro, "Parar no primeiro erro", "").clicked() {
                t.parar_no_erro = !t.parar_no_erro;
            }
            if t.rodando && t.vezes.trim() != "1" {
                ui.add_space(8.);
                pecas::linha(ui, format!("Volta {} de {}", t.volta, t.vezes.trim()), media(13.), c.texto);
            }
        });
        ui.painter().hline(corte.0.x_range(), corte.0.top(), Stroke::new(1., c.linha));
        let area = corte.0;
        let lado = t.escolhido.is_some() && area.width() > 640.;
        let lista = if lado { area.with_max_x(area.left() + (area.width() * 0.42).max(300.)) } else { area };
        if t.itens.is_empty() {
            pecas::dentro(ui, area, |ui| vazio(ui, Icone::Tocar, "Nada para rodar", "Esta pasta não tem nenhum request.", |_| {}));
            return;
        }
        let mut escolher = None;
        let mut u = ui.new_child(UiBuilder::new().max_rect(lista.shrink2(vec2(0., 4.))).layout(Layout::top_down(Align::Min)));
        pecas::linhas(&mut u, ("rodar", &t.id), 44., t.itens.len(), None, |ui, i, r| {
            let x = &mut t.itens[i];
            let resp = ui.interact(r.shrink2(vec2(8., 1.)), Id::unique(("rodar", chave, i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::ListItem, true, x.nome.as_str()));
            if t.escolhido == Some(i) || resp.hovered() {
                ui.painter().rect_filled(r.shrink2(vec2(8., 1.)), 9, if t.escolhido == Some(i) { c.escolhido } else { com_alfa(c.realce, 0.7) });
            }
            let marca = Rect::from_min_size(r.min + vec2(14., 10.), vec2(26., 24.));
            pecas::dentro(ui, marca, |ui| {
                if pecas::caixa(ui, x.ligado, "", &format!("Rodar {}", x.nome)).clicked() {
                    x.ligado = !x.ligado;
                }
            });
            let p = &ui.painter().clone();
            p.text(pos2(r.left() + 84., r.center().y), egui::Align2::RIGHT_CENTER, metodo_curto(&x.metodo), mono_forte(10.5), cor_do_metodo(&x.metodo));
            let livre = Rect::from_min_max(pos2(r.left() + 94., r.top()), pos2(r.right() - 20., r.bottom()));
            let fim = match &x.estado {
                Estado::Espera => livre.right(),
                Estado::Andando => {
                    pecas::dentro(ui, Rect::from_center_size(pos2(livre.right() - 10., r.center().y), vec2(16., 16.)), |ui| pecas::girando(ui, 16.));
                    livre.right() - 24.
                }
                Estado::Faltam(v) => escrever_fim(p, livre, &format!("sem valor: {}", v.join(", ")), normal(12.), c.aviso.texto),
                Estado::Feito(f) => {
                    let mut fim = escrever_fim(p, livre, &tempo(f.ms), normal(12.), c.apagado) - 8.;
                    let mut por = |t: &str, tom| {
                        fim -= pecas::largura_da_etiqueta(p, false, t, 150.);
                        pecas::pintar_etiqueta(p, pos2(fim, r.center().y), None, t, tom, 150.);
                        fim -= 6.;
                    };
                    match &f.falha {
                        Some(e) => por(if e.parado { "cancelado" } else { "sem resposta" }, c.ruim),
                        None => por(&f.status.to_string(), tom_do_status(f.status)),
                    }
                    if let Some((t, bom)) = placar(f) {
                        por(&t, if bom { c.bom } else { c.ruim });
                    }
                    fim
                }
            };
            let nome = escrever(p, livre.with_max_x(fim - 8.), &x.nome, media(13.5), if x.ligado { c.texto } else { c.apagado });
            if fim - nome > 80. {
                escrever(p, Rect::from_min_max(pos2(nome + 12., r.top()), pos2(fim - 10., r.bottom())), &x.onde, normal(12.), c.apagado);
            }
            if resp.clicked() {
                escolher = Some(i);
            }
        });
        if let Some(i) = escolher {
            if t.escolhido == Some(i) {
                t.escolhido = None;
            } else {
                t.escolhido = Some(i);
                match &t.itens[i].estado {
                    Estado::Feito(f) => t.quadro.trocar(f.clone()),
                    _ => t.quadro.chegou = None,
                }
            }
        }
        if lado {
            let r = area.with_min_x(lista.right() + 1.);
            ui.painter().vline(lista.right(), area.y_range(), Stroke::new(1., c.linha));
            match t.quadro.chegou.clone() {
                Some(f) => {
                    for x in t.quadro.ver(ui, Id::unique(("quadro do rodar", chave)), r, &mut self.ajustes.quebrar, false) {
                        self.fazer_do_quadro(&f, x);
                    }
                }
                None => {
                    let id = t.escolhido.map(|i| t.itens[i].id.clone()).unwrap_or_default();
                    pecas::dentro(ui, r, |ui| {
                        vazio(ui, Icone::Relogio, "Este ainda não rodou", "", |ui| {
                            if Botao::novo("Abrir o request").ver(ui).clicked() {
                                self.logo(move |a| a.abrir_request(&id));
                            }
                        });
                    });
                }
            }
        }
    }
}
