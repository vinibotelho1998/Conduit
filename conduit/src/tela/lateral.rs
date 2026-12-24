//! A lateral: o workspace, a busca, a árvore de requests e o que mais mora ali.
use super::{
    Conduit, Pedido, Vista,
    abas::{IdDe, cor_do_metodo, metodo_curto},
    escrita::por_cursor,
    tecla_de,
};
use crate::nucleo::modelo::{No, Ordem};
use base::{
    cor::{com_alfa, misturar},
    icones::{self, Icone},
    moldura::ComMoldura,
    pecas::{self, Botao, Campo, Corte, Item, Menu, escrever, menu_de_contexto, menu_do_botao, parecido, vazio},
    sistema,
    tema::{cores, forte, media, mono_forte, normal},
    texto::sem_acento,
};
use egui::{Align, CursorIcon, Id, Key, Layout, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use std::{collections::HashSet, time::SystemTime};

#[derive(Default)]
pub struct Lateral {
    pub primeira_aba: usize,
    pub variaveis: bool,
    pub busca_de_variavel: String,
    /// O item a deixar à vista na árvore.
    pub mostrar: Option<String>,
    /// Alguma coisa que a árvore mostra mudou.
    pub mudou: bool,
    pub rascunhos_vistos: Option<SystemTime>,
    pub busca: String,
    pub escolhido: Option<String>,
    vistos: Option<(u64, String, bool)>,
    linhas: Vec<Linha>,
    com_erro: HashSet<String>,
}

#[derive(Clone)]
struct Linha {
    id: String,
    nome: String,
    nivel: u16,
    tipo: Tipo,
}

#[derive(Clone)]
enum Tipo {
    Titulo,
    Grupo { aberto: bool, quantos: usize, raiz: bool },
    Request { metodo: String, sujo: bool, favorito: bool, onde: String },
}

struct ArrastaNo(String);

const ALTA: f32 = 30.;

impl Conduit {
    fn montar_arvore(&mut self) {
        let sujos: HashSet<String> = self.abas.iter().filter_map(|a| a.editor()).filter(|e| e.sujo && !e.solto).map(|e| e.id.clone()).collect();
        let Some(w) = &self.ws else { return };
        let l = &mut self.lateral;
        let mostrar = l.mostrar.is_some();
        let sujos_antes: HashSet<&String> = l.linhas.iter().filter(|x| matches!(x.tipo, Tipo::Request { sujo: true, .. })).map(|x| &x.id).collect();
        let sujou = l.busca.is_empty() && !sujos.iter().all(|s| sujos_antes.contains(s) || w.rascunhos.contains_key(s)) || sujos_antes.iter().any(|s| !sujos.contains(*s) && !w.rascunhos.contains_key(*s));
        let chave = (w.versao, l.busca.clone(), mostrar);
        if !l.mudou && !sujou && l.vistos.as_ref() == Some(&chave) {
            return;
        }
        l.mudou = false;
        l.vistos = Some(chave);
        l.linhas.clear();
        let a = &w.arvore;
        let uso = if matches!(a.ordem, Ordem::Usado | Ordem::Recente) { w.historico.uso() } else { Default::default() };
        // O que deu errado no último envio ganha um ponto vermelho.
        l.com_erro.clear();
        let mut vistos = HashSet::new();
        for r in w.historico.lista.iter().take(3000).filter(|r| !r.request.is_empty()) {
            if vistos.insert(r.request.as_str()) && (!r.ok || r.status >= 400) {
                l.com_erro.insert(r.request.clone());
            }
        }
        let sujo = |id: &str| sujos.contains(id) || w.rascunhos.contains_key(id);
        let linha = |n: &No, nivel, onde: String| -> Linha {
            let tipo = match (n.como_request(), n.como_grupo()) {
                (Some(r), _) => Tipo::Request { metodo: r.metodo.clone(), sujo: sujo(&n.id), favorito: r.favorito, onde },
                (_, Some(g)) => Tipo::Grupo { aberto: g.aberto, quantos: n.quantos(), raiz: nivel == 0 },
                _ => unreachable!(),
            };
            Linha { id: n.id.clone(), nome: n.nome.clone(), nivel, tipo }
        };
        let q = l.busca.trim().to_owned();
        if !q.is_empty() {
            // Procurando, vira uma lista só, do mais parecido para o menos.
            let mut v: Vec<(i32, Linha)> = Vec::new();
            a.andar(&mut |n, pais| {
                let onde = pais.iter().map(|p| p.nome.as_str()).collect::<Vec<_>>().join(" / ");
                let nota = match n.como_request() {
                    Some(r) => parecido(&q, &format!("{} {}", r.metodo, n.nome)).map(|p| p + 40).or_else(|| sem_acento(&r.url).contains(&sem_acento(&q)).then_some(10)).or_else(|| parecido(&q, &format!("{onde} {}", n.nome)).map(|p| p / 2)),
                    None => parecido(&q, &n.nome),
                };
                if let Some(p) = nota {
                    v.push((p, linha(n, 0, onde)));
                }
            });
            v.sort_by_key(|(p, _)| -p);
            l.linhas = v.into_iter().take(400).map(|(_, l)| l).collect();
            return;
        }
        if let Some(id) = &l.mostrar {
            // Abre o caminho até ele só na tela, sem gravar nada.
            l.escolhido = Some(id.clone());
        }
        let caminho: HashSet<String> = l.mostrar.iter().flat_map(|id| a.linhagem(id)).map(|n| n.id.clone()).collect();
        let mut favoritos = Vec::new();
        a.andar(&mut |n, pais| {
            if n.como_request().is_some_and(|r| r.favorito) {
                favoritos.push(linha(n, 0, pais.last().map(|p| p.nome.clone()).unwrap_or_default()));
            }
        });
        if !favoritos.is_empty() {
            l.linhas.push(Linha { id: String::new(), nome: "Favoritos".into(), nivel: 0, tipo: Tipo::Titulo });
            l.linhas.extend(favoritos);
            l.linhas.push(Linha { id: String::new(), nome: "Collections".into(), nivel: 0, tipo: Tipo::Titulo });
        }
        type Uso = std::collections::HashMap<String, (usize, i64)>;
        fn descer(v: &[No], nivel: u16, ordem: Ordem, uso: &Uso, caminho: &HashSet<String>, linha: &dyn Fn(&No, u16, String) -> Linha, fora: &mut Vec<Linha>) {
            let mut ordenados: Vec<&No> = v.iter().collect();
            if nivel > 0 {
                let usado = |n: &No| uso.get(&n.id).copied().unwrap_or_default();
                match ordem {
                    Ordem::Manual => {}
                    Ordem::Nome => ordenados.sort_by_key(|n| (n.e_request(), sem_acento(&n.nome))),
                    Ordem::Metodo => ordenados.sort_by_key(|n| (n.e_request(), n.como_request().map(|r| r.metodo.clone()), sem_acento(&n.nome))),
                    Ordem::Usado => ordenados.sort_by_key(|n| (n.e_request(), std::cmp::Reverse(usado(n).0))),
                    Ordem::Recente => ordenados.sort_by_key(|n| (n.e_request(), std::cmp::Reverse(usado(n).1))),
                }
            }
            for n in ordenados {
                let mut l = linha(n, nivel, String::new());
                let mut desce = false;
                if let Tipo::Grupo { aberto, .. } = &mut l.tipo {
                    *aberto |= caminho.contains(&n.id);
                    desce = *aberto;
                }
                fora.push(l);
                if desce {
                    descer(n.itens(), nivel + 1, ordem, uso, caminho, linha, fora);
                }
            }
        }
        descer(&a.collections, 0, a.ordem, &uso, &caminho, &linha, &mut l.linhas);
    }

    pub fn ver_lateral(&mut self, ui: &mut Ui, onde: Rect) {
        let mut corte = Corte(onde);
        self.botao_do_workspace(ui, corte.topo(40., 6.));
        self.vistas(ui, corte.topo(34., 8.));
        let base = corte.base(34., 6.);
        self.pe_da_lateral(ui, base);
        match self.vista {
            Vista::Requests => self.ver_requests(ui, corte.0),
            Vista::Historico => self.ver_historico(ui, corte.0),
            Vista::Servidores => self.ver_servidores(ui, corte.0),
        }
    }

    fn botao_do_workspace(&mut self, ui: &mut Ui, r: Rect) {
        let c = cores();
        let Some(w) = self.ws.as_ref().map(|w| w.w.clone()) else { return };
        let resp = ui.interact(r, Id::unique("workspace"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::ComboBox, true, format!("Workspace {}", w.nome)));
        if resp.hovered() {
            ui.painter().rect_filled(r, 11, com_alfa(c.texto, 0.05));
        }
        let cor = super::janelas::cor_do_workspace(&w.cor);
        let q = Rect::from_center_size(pos2(r.left() + 20., r.center().y), vec2(24., 24.));
        ui.painter().rect_filled(q, 8, cor);
        let letra: String = w.nome.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
        ui.painter().text(q.center(), egui::Align2::CENTER_CENTER, letra, forte(13.), if base::cor::contraste(cor, egui::Color32::WHITE) > 3. { egui::Color32::WHITE } else { egui::Color32::from_gray(20) });
        let fim = escrever(ui.painter(), Rect::from_min_max(pos2(r.left() + 42., r.top()), pos2(r.right() - 28., r.bottom())), &w.nome, forte(14.5), c.texto);
        icones::pintar(ui.painter(), Rect::from_center_size(pos2(fim + 14., r.center().y), vec2(12., 12.)), Icone::SetaBaixo, 12., c.apagado);
        let lista = self.registro.as_ref().map(|r| r.lista()).unwrap_or_default();
        let mut p = None;
        menu_do_botao(&resp, 260., |m| {
            for x in &lista {
                if m.com(Item::novo(None, x.nome.as_str()).marcado(x.id == w.id)) && x.id != w.id {
                    p = Some(Pedido::Workspace(x.id.clone()));
                }
            }
            m.separar();
            if m.item(Icone::Mais, "Novo workspace") {
                p = Some(Pedido::NovoWorkspace);
            }
            if m.item(Icone::Ajustes, "Organizar workspaces") {
                p = Some(Pedido::Workspaces);
            }
            if m.item(Icone::Pasta, "Abrir a pasta deste") {
                p = Some(Pedido::PastaDoWorkspace);
            }
        });
        if let Some(p) = p {
            self.pedir(p);
        }
    }

    fn vistas(&mut self, ui: &mut Ui, r: Rect) {
        let c = cores();
        let l = (r.width() - 8.) / 3.;
        for (i, (v, icone, nome)) in [(Vista::Requests, Icone::Lista, "Requests"), (Vista::Historico, Icone::Historico, "Histórico"), (Vista::Servidores, Icone::Disco, "Servidores")].into_iter().enumerate() {
            let q = Rect::from_min_size(pos2(r.left() + i as f32 * (l + 4.), r.top()), vec2(l, r.height()));
            let resp = ui.interact(q, Id::unique(("vista", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let esta = self.vista == v;
            resp.widget_info(|| egui::WidgetInfo::selected(egui::accesskit::Role::Tab, true, esta, nome));
            if resp.clicked() {
                self.vista = v;
                self.guardar_logo();
            }
            let t = ui.ctx().animate_bool_with_time(resp.id.with("t"), esta, 0.12);
            let p = ui.painter();
            p.rect_filled(q, 9, misturar(com_alfa(c.texto, if resp.hovered() { 0.05 } else { 0. }), c.marca.fundo, t));
            let g = p.layout_no_wrap(nome.into(), media(12.5), misturar(c.suave, c.marca.texto, t));
            // Sem espaço para o nome, fica só o desenho.
            let cabe = g.size().x + 26. < q.width();
            let x = if cabe { q.center().x - (g.size().x + 20.) / 2. } else { q.center().x - 7.5 };
            icones::pintar(p, Rect::from_min_size(pos2(x, q.top()), vec2(15., q.height())), icone, 14.5, misturar(c.apagado, c.marca.texto, t));
            if cabe {
                p.galley(pos2(x + 20., q.center().y - g.size().y / 2.), g, c.texto);
            } else {
                pecas::dica(resp, nome, None);
            }
        }
    }

    fn pe_da_lateral(&mut self, ui: &mut Ui, r: Rect) {
        let mut p = None;
        pecas::em_fila(ui, r, |ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            for (icone, nome, pedido) in [
                (Icone::Baixar, "Importar", Pedido::Importar),
                (Icone::Enviar, "Exportar", Pedido::Exportar),
                (Icone::Cereja, "Cookies", Pedido::Cookies),
                (Icone::Cadeado, "Certificados", Pedido::Certificados),
                (Icone::PainelBaixo, "Registro desta sessão", Pedido::Console),
            ] {
                if Botao::so_icone(icone, nome).leve().altura(30.).ativo(pedido == Pedido::Console && self.console.aberto).atalho(tecla_de(&pedido)).ver(ui).clicked() {
                    p = Some(pedido);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if Botao::so_icone(Icone::Ajustes, "Ajustes").leve().altura(30.).atalho(tecla_de(&Pedido::Ajustes)).ver(ui).clicked() {
                    p = Some(Pedido::Ajustes);
                }
            });
        });
        if let Some(p) = p {
            self.pedir(p);
        }
    }

    fn ver_requests(&mut self, ui: &mut Ui, onde: Rect) {
        let c = cores();
        let mut corte = Corte(onde);
        let topo = corte.topo(34., 6.);
        let mut pedido = None;
        pecas::do_fim(ui, topo, |ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            let b = Botao::so_icone(Icone::Ordenar, "Ordem da lista").leve().altura(30.).ver(ui);
            menu_do_botao(&b, 230., |m| {
                let atual = self.arvore().ordem;
                for o in Ordem::TODAS {
                    if m.com(Item::novo(None, o.nome()).marcado(o == atual)) {
                        self.mudar(|a| a.ordem = o);
                    }
                }
                m.separar();
                if m.item(Icone::Juntar, "Recolher tudo") {
                    self.lateral.mostrar = None;
                    self.mudar(|a| {
                        fn fechar(v: &mut [No]) {
                            for n in v {
                                if let Some(g) = n.grupo_mut() {
                                    g.aberto = false;
                                    fechar(&mut g.itens);
                                }
                            }
                        }
                        fechar(&mut a.collections);
                    });
                }
            });
            let b = Botao::so_icone(Icone::Mais, "Criar").leve().altura(30.).ver(ui);
            menu_do_botao(&b, 230., |m| {
                for (i, n, p) in [(Icone::Enviar, "Novo request", Pedido::NovoRequest), (Icone::PastaMais, "Nova pasta", Pedido::NovaPasta), (Icone::Cubo, "Nova collection", Pedido::NovaCollection), (Icone::Globo, "Novo ambiente", Pedido::NovoAmbiente)] {
                    if m.com(Item::novo(i, n).atalho(tecla_de(&p))) {
                        pedido = Some(p);
                    }
                }
                m.separar();
                if m.com(Item::novo(Icone::Terminal, "Colar um cURL").atalho(tecla_de(&Pedido::ColarCurl))) {
                    pedido = Some(Pedido::ColarCurl);
                }
            });
            let largura = ui.available_width();
            Campo::busca(&mut self.lateral.busca, "Procurar request").limpavel().altura(32.).largura(largura).id(Id::unique("busca de request")).ver(ui);
        });
        self.montar_arvore();
        self.avisos_do_workspace(ui, &mut corte);
        let linhas = std::mem::take(&mut self.lateral.linhas);
        if linhas.is_empty() {
            let (nome, texto) = if self.lateral.busca.trim().is_empty() { ("Nenhum request", "Crie o primeiro, ou importe de outro programa.") } else { ("Nada encontrado", "Nenhum nome ou endereço combina.") };
            pecas::dentro(ui, corte.0, |ui| vazio(ui, Icone::Lista, nome, texto, |_| {}));
        } else {
            self.desenhar_arvore(ui, corte.0, &linhas, &mut pedido);
        }
        if self.lateral.linhas.is_empty() {
            self.lateral.linhas = linhas;
        }
        let _ = c;
        if let Some(p) = pedido {
            self.pedir(p);
        }
    }

    /// O que precisa de atenção neste workspace, antes da árvore.
    fn avisos_do_workspace(&mut self, ui: &mut Ui, corte: &mut Corte) {
        let c = cores();
        let Some(w) = &self.ws else { return };
        let (ilegiveis, cofre) = (w.ilegiveis.clone(), w.cofre_fechado.clone());
        if !ilegiveis.is_empty() {
            let r = corte.topo(34., 6.);
            let resp = ui.interact(r, Id::unique("ilegiveis"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            ui.painter().rect_filled(r, 9, c.ruim.fundo);
            icones::pintar(ui.painter(), Rect::from_min_size(r.min + vec2(9., 0.), vec2(16., r.height())), Icone::Alerta, 14., c.ruim.texto);
            escrever(ui.painter(), r.with_min_x(r.left() + 32.).with_max_x(r.right() - 8.), &format!("{} não abriu", base::texto::plural(ilegiveis.len(), "arquivo", "arquivos")), media(12.5), c.ruim.texto);
            if resp.clicked() {
                let t: String = ilegiveis.iter().map(|(a, m)| format!("{a}\n    {m}\n\n")).collect();
                self.mostrar(base::moldura::Texto::novo("Arquivos que não abriram", format!("Eles continuam como estão no disco, e o resto do workspace funciona.\n\n{t}")));
            }
        }
        if let Some(m) = cofre {
            let r = corte.topo(34., 6.);
            let resp = ui.interact(r, Id::unique("cofre"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            ui.painter().rect_filled(r, 9, c.aviso.fundo);
            icones::pintar(ui.painter(), Rect::from_min_size(r.min + vec2(9., 0.), vec2(16., r.height())), Icone::Cadeado, 14., c.aviso.texto);
            escrever(ui.painter(), r.with_min_x(r.left() + 32.).with_max_x(r.right() - 8.), "O cofre não abriu", media(12.5), c.aviso.texto);
            if resp.clicked() {
                self.mostrar(base::moldura::Texto::novo("O cofre não abriu", format!("{m}\n\nAs variáveis secretas ficam sem valor até você digitar de novo.")));
            }
        }
    }

    fn desenhar_arvore(&mut self, ui: &mut Ui, onde: Rect, linhas: &[Linha], pedido: &mut Option<Pedido>) {
        let c = cores();
        let id = Id::unique("arvore");
        let foco = ui.memory(|m| m.has_focus(id));
        let buscando = !self.lateral.busca.trim().is_empty();
        let manual = self.arvore().ordem == Ordem::Manual;
        let aberta = self.aba().and_then(|a| match &a.c {
            super::abas::Conteudo::Request(e) => Some(e.id.clone()),
            super::abas::Conteudo::Grupo(g) => Some(g.id.clone()),
            _ => None,
        });
        // Rola só quando alguém pede, para não brigar com quem está rolando.
        let alvo = self.lateral.mostrar.take().and_then(|m| linhas.iter().rposition(|l| l.id == m));
        if alvo.is_some() {
            // O caminho aberto na tela vira o estado de verdade.
            let fechados: Vec<String> = linhas.iter().filter(|l| matches!(l.tipo, Tipo::Grupo { aberto: true, .. }) && self.no(&l.id).and_then(No::como_grupo).is_some_and(|g| !g.aberto)).map(|l| l.id.clone()).collect();
            if !fechados.is_empty() {
                self.mudar(|a| fechados.iter().for_each(|i| if let Some(g) = a.no_mut(i).and_then(No::grupo_mut) { g.aberto = true }));
            }
        }
        let mut virar = None;
        let mut mover = None;
        let mut u = ui.new_child(UiBuilder::new().max_rect(onde).layout(Layout::top_down(Align::Min)));
        let com_erro = std::mem::take(&mut self.lateral.com_erro);
        pecas::linhas(&mut u, "requests", ALTA, linhas.len(), alvo, |ui, i, r| {
            let l = &linhas[i];
            if matches!(l.tipo, Tipo::Titulo) {
                escrever(ui.painter(), r.shrink2(vec2(8., 0.)).with_min_y(r.top() + 6.), &l.nome, media(12.), c.apagado);
                return;
            }
            let resp = ui.interact(r, ui.id_salt_(&l.id, i as u64), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::accesskit::Role::TreeItem, true, aberta.as_ref() == Some(&l.id), l.nome.as_str()));
            let caixa = r.shrink2(vec2(0., 1.));
            let p = ui.painter().clone();
            let escolhido = self.lateral.escolhido.as_ref() == Some(&l.id);
            if aberta.as_ref() == Some(&l.id) {
                p.rect_filled(caixa, 8, c.escolhido);
            } else if resp.hovered() {
                p.rect_filled(caixa, 8, com_alfa(c.texto, 0.05));
            }
            if escolhido && foco {
                p.rect_stroke(caixa, 8, Stroke::new(1.5, com_alfa(c.destaque, 0.7)), egui::StrokeKind::Inside);
            }
            for k in 1..=l.nivel {
                let x = r.left() + 14. + f32::from(k - 1) * 14.;
                p.vline(x, r.y_range(), Stroke::new(1., com_alfa(c.linha_forte, 0.45)));
            }
            let x = r.left() + 6. + f32::from(l.nivel) * 14.;
            let mut livre = Rect::from_min_max(pos2(x, r.top()), pos2(r.right() - 8., r.bottom()));
            match &l.tipo {
                Tipo::Titulo => {}
                Tipo::Grupo { aberto, quantos, raiz } => {
                    icones::pintar(&p, Rect::from_min_size(livre.min, vec2(14., ALTA)), if *aberto && !buscando { Icone::SetaBaixo } else { Icone::SetaDireita }, 11., c.apagado);
                    let icone = if *raiz && !buscando { Icone::Cubo } else if *aberto { Icone::PastaAberta } else { Icone::Pasta };
                    icones::pintar(&p, Rect::from_min_size(livre.min + vec2(17., 0.), vec2(16., ALTA)), icone, 15., if *raiz { c.destaque } else { c.suave });
                    livre.min.x += 39.;
                    let fim = pecas::escrever_fim(&p, livre, &if *quantos > 0 { quantos.to_string() } else { String::new() }, normal(11.5), c.apagado);
                    livre.max.x = fim - 8.;
                    escrever(&p, livre, &l.nome, if *raiz { forte(13.5) } else { media(13.5) }, c.texto);
                }
                Tipo::Request { metodo, sujo, favorito, onde } => {
                    p.text(pos2(livre.left() + 34., r.center().y), egui::Align2::RIGHT_CENTER, metodo_curto(metodo), mono_forte(9.5), cor_do_metodo(metodo));
                    livre.min.x += 41.;
                    if *sujo {
                        p.circle_filled(pos2(livre.right() - 4., r.center().y), 3.5, c.destaque);
                        livre.max.x -= 14.;
                    } else if com_erro.contains(&l.id) {
                        p.circle_filled(pos2(livre.right() - 4., r.center().y), 2.5, com_alfa(c.ruim.cor, 0.85));
                        livre.max.x -= 14.;
                    }
                    if *favorito && onde.is_empty() {
                        icones::pintar(&p, Rect::from_min_size(pos2(livre.right() - 15., r.top()), vec2(15., ALTA)), Icone::Estrela, 14., c.aviso.cor);
                        livre.max.x -= 18.;
                    }
                    let fim = escrever(&p, livre, &l.nome, normal(13.5), c.texto);
                    if !onde.is_empty() && livre.right() - fim > 50. {
                        pecas::escrever_fim(&p, livre.with_min_x(fim + 12.), onde, normal(11.5), c.apagado);
                    }
                }
            }
            if resp.clicked() || resp.secondary_clicked() {
                self.lateral.escolhido = Some(l.id.clone());
                ui.memory_mut(|m| m.request_focus(id));
            }
            if resp.clicked() {
                match l.tipo {
                    Tipo::Grupo { .. } if !buscando => virar = Some(l.id.clone()),
                    _ => *pedido = Some(Pedido::Abrir(l.id.clone())),
                }
            }
            if resp.double_clicked() && matches!(l.tipo, Tipo::Grupo { .. }) {
                *pedido = Some(Pedido::Abrir(l.id.clone()));
            }
            menu_de_contexto(&resp, |m| self.menu_do_no(m, l, pedido));
            // Arrastar move dentro da árvore.
            resp.dnd_set_drag_payload(ArrastaNo(l.id.clone()));
            let onde = |ui: &Ui| {
                let y = ui.input(|i| i.pointer.interact_pos()).map_or(0.5, |m| (m.y - r.top()) / r.height());
                let grupo = matches!(l.tipo, Tipo::Grupo { .. });
                if grupo && (!manual || (0.28..0.72).contains(&y)) { Lugar::Dentro } else if y < 0.5 { Lugar::Antes } else { Lugar::Depois }
            };
            if !buscando {
                if resp.dnd_hover_payload::<ArrastaNo>().is_some_and(|v| v.0 != l.id) {
                    match onde(ui) {
                        Lugar::Dentro => drop(p.rect_stroke(caixa, 8, Stroke::new(2., c.destaque), egui::StrokeKind::Inside)),
                        Lugar::Antes => drop(p.hline(livre.x_range(), r.top(), Stroke::new(2., c.destaque))),
                        Lugar::Depois => drop(p.hline(livre.x_range(), r.bottom(), Stroke::new(2., c.destaque))),
                    }
                }
                if let Some(v) = resp.dnd_release_payload::<ArrastaNo>().filter(|v| v.0 != l.id) {
                    mover = Some((v.0.clone(), l.id.clone(), onde(ui)));
                }
            }
        });
        self.lateral.com_erro = com_erro;
        self.teclas_da_arvore(ui, id, linhas, &mut virar, pedido);
        if let Some(v) = virar {
            self.mudar(|a| { let _ = a.no_mut(&v).and_then(No::grupo_mut).map(|g| g.aberto = !g.aberto); });
        }
        if let Some((de, para, lugar)) = mover {
            self.mover_para(&de, &para, lugar);
        }
    }

    fn teclas_da_arvore(&mut self, ui: &Ui, id: Id, linhas: &[Linha], virar: &mut Option<String>, pedido: &mut Option<Pedido>) {
        ui.interact(Rect::NOTHING, id, Sense::focusable_noninteractive());
        if !ui.memory(|m| m.has_focus(id)) {
            return;
        }
        ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { tab: false, horizontal_arrows: true, vertical_arrows: true, escape: false }));
        let Some(i) = self.lateral.escolhido.as_ref().and_then(|e| linhas.iter().rposition(|l| l.id == *e)) else { return };
        let k = |k| ui.input(|x| x.key_pressed(k) && x.modifiers.is_none());
        let ir = |j: Option<usize>| j.map(|j| linhas[j].id.clone());
        let vale = |j: &usize| !matches!(linhas[*j].tipo, Tipo::Titulo);
        let novo = if k(Key::ArrowDown) { ir((i + 1..linhas.len()).find(vale)) } else if k(Key::ArrowUp) { ir((0..i).rev().find(vale)) } else { None };
        if let Some(n) = novo {
            self.lateral.mostrar = Some(n.clone());
            self.lateral.escolhido = Some(n);
            ui.ctx().request_repaint();
        }
        match &linhas[i].tipo {
            Tipo::Grupo { aberto, .. } => {
                if (k(Key::ArrowRight) && !aberto) || (k(Key::ArrowLeft) && *aberto) || k(Key::Enter) {
                    *virar = Some(linhas[i].id.clone());
                }
            }
            _ if k(Key::Enter) => *pedido = Some(Pedido::Abrir(linhas[i].id.clone())),
            _ => {}
        }
        if k(Key::Delete) {
            *pedido = Some(Pedido::Excluir);
        }
    }

    fn menu_do_no(&mut self, m: &mut Menu<'_>, l: &Linha, pedido: &mut Option<Pedido>) {
        let id = l.id.clone();
        self.lateral.escolhido = Some(id.clone());
        match &l.tipo {
            Tipo::Titulo => return,
            Tipo::Grupo { .. } => {
                if m.item(Icone::Mais, "Novo request aqui") {
                    self.novo_request_em(&id);
                }
                if m.item(Icone::PastaMais, "Nova pasta aqui") {
                    self.nova_pasta(Some(id.clone()));
                }
                if m.item(Icone::Tocar, "Rodar tudo") {
                    self.abrir_rodar(&id);
                }
                if m.item(Icone::Ajustes, "Variáveis e acesso") {
                    *pedido = Some(Pedido::Abrir(id.clone()));
                }
            }
            Tipo::Request { favorito, .. } => {
                if m.item(Icone::Enviar, "Abrir e enviar") {
                    let id = id.clone();
                    self.logo(move |a| {
                        a.abrir_request(&id);
                        a.enviar(a.atual, false);
                    });
                }
                if m.item(Icone::Estrela, if *favorito { "Tirar dos favoritos" } else { "Marcar como favorito" }) {
                    self.favoritar(&id);
                }
                if m.item(Icone::Terminal, "Copiar como cURL") {
                    self.copiar_curl(&id);
                }
            }
        }
        m.separar();
        if m.com(Item::novo(Icone::Editar, "Renomear").atalho("F2")) {
            self.renomear(&id);
        }
        if m.com(Item::novo(Icone::Copiar, "Duplicar").atalho(tecla_de(&Pedido::Duplicar))) {
            self.duplicar(&id);
        }
        if m.item(Icone::FlechaDireita, "Mover para") {
            self.pedir_lugar(&id);
        }
        if matches!(l.tipo, Tipo::Grupo { .. }) && m.item(Icone::Baixar, "Exportar") {
            self.abrir_exportar(Some(id.clone()));
        }
        if m.item(Icone::Pasta, "Mostrar o arquivo") {
            self.mostrar_arquivo(&id);
        }
        m.separar();
        if m.com(Item::novo(Icone::Lixeira, "Excluir").perigo().atalho("Del")) {
            self.excluir(&id);
        }
    }

    pub fn mostrar_arquivo(&mut self, id: &str) {
        let Some(w) = &self.ws else { return };
        let r = w.disco.lock().unwrap_or_else(|e| e.into_inner()).arquivo_de(id);
        match r {
            Some(p) => drop(sistema::mostrar_na_pasta(&p)),
            None => drop(sistema::abrir_caminho(&w.w.pasta)),
        }
    }

    pub fn focar_busca(&mut self) {
        self.ajustes.lateral_aberta = true;
        self.vista = Vista::Requests;
        let n = self.lateral.busca.chars().count();
        por_cursor(&self.ctx, Id::unique("busca de request"), n);
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lugar {
    Antes,
    Depois,
    Dentro,
}
