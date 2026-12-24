//! Uma collection ou pasta: o que tem dentro, as variáveis e a autenticação que ela dá.
use super::{
    Conduit, Pedido,
    abas::{cor_do_metodo, metodo_curto},
    acesso,
    editor::{Fio, quantos_requests, secoes},
    resposta::tom_do_status,
    tabela::{Tabela, cabeca},
};
use crate::nucleo::{
    auth,
    modelo::{Linha, No, TipoDeAuth},
};
use base::{
    icones::{self, Icone},
    moldura::ComMoldura,
    pecas::{self, Botao, Corte, Item, escrever, menu_do_botao, vazio},
    tema::{cores, forte, media, mono, mono_forte, normal},
    texto::faz,
};
use egui::{Align, CursorIcon, Id, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Secao {
    #[default]
    Dentro,
    Variaveis,
    Acesso,
}

pub struct Tela {
    pub id: String,
    secao: Secao,
}

impl Tela {
    pub fn nova(id: &str) -> Self {
        Self { id: id.into(), secao: Secao::default() }
    }
}

impl Conduit {
    pub fn ver_grupo(&mut self, ui: &mut Ui, onde: Rect, t: &mut Tela) {
        let c = cores();
        let Some((nome, mut g)) = self.no(&t.id).and_then(|n| Some((n.nome.clone(), n.como_grupo()?.clone()))) else { return };
        let raiz = self.arvore().collections.iter().any(|n| n.id == t.id);
        let quantos: usize = g.itens.iter().map(No::quantos).sum();
        let mut corte = Corte(onde);
        let topo = corte.topo(66., 0.).shrink2(vec2(16., 0.));
        pecas::do_fim(ui, topo, |ui| {
            let b = Botao::so_icone(Icone::OpcoesEmPe, "Mais da pasta").leve().ver(ui);
            menu_do_botao(&b, 220., |m| {
                if m.com(Item::novo(Icone::Editar, "Renomear").atalho("F2")) {
                    self.renomear(&t.id);
                }
                if m.item(Icone::Copiar, "Duplicar") {
                    self.duplicar(&t.id);
                }
                if m.item(Icone::PastaMais, "Nova pasta aqui") {
                    self.nova_pasta(Some(t.id.clone()));
                }
                if m.item(Icone::Baixar, "Exportar") {
                    self.abrir_exportar(Some(t.id.clone()));
                }
                m.separar();
                if m.com(Item::novo(Icone::Lixeira, "Excluir").perigo()) {
                    self.excluir(&t.id);
                }
            });
            if Botao::novo("Rodar tudo").icone(Icone::Tocar).principal().desligado_se((quantos == 0).then_some("Não há nenhum request aqui")).ver(ui).clicked() {
                let id = t.id.clone();
                self.logo(move |a| a.abrir_rodar(&id));
            }
            if Botao::novo("Novo request").icone(Icone::Mais).leve().ver(ui).clicked() {
                self.novo_request_em(&t.id);
            }
            let r = ui.available_rect_before_wrap();
            let q = Rect::from_min_size(pos2(r.left(), r.center().y - 17.), vec2(34., 34.));
            ui.painter().rect_filled(q, 11, c.marca.fundo);
            icones::pintar(ui.painter(), q, if raiz { Icone::Cubo } else { Icone::Pasta }, 18., c.marca.texto);
            let x = Rect::from_min_max(pos2(q.right() + 12., r.center().y - 19.), pos2(r.right() - 8., r.center().y + 1.));
            escrever(ui.painter(), x, &nome, forte(16.), c.texto);
            let onde: String = self.arvore().linhagem(&t.id).iter().map(|n| n.nome.as_str()).collect::<Vec<_>>().join(" / ");
            escrever(ui.painter(), x.translate(vec2(0., 20.)), &if onde.is_empty() { quantos_requests(quantos) } else { format!("{}, em {onde}", quantos_requests(quantos)) }, normal(12.5), c.suave);
        });
        let lista = [Fio::novo(Secao::Dentro, "Dentro").conta(g.itens.len()), Fio::novo(Secao::Variaveis, "Variáveis").conta(g.variaveis.iter().filter(|l| !l.vazia()).count()), Fio::novo(Secao::Acesso, "Acesso").ponto(!matches!(g.auth.tipo(), TipoDeAuth::Herdar | TipoDeAuth::Nenhuma))];
        let id = Id::unique(("grupo", &t.id));
        secoes(ui, id.with("secoes"), corte.topo(36., 0.), &mut t.secao, &lista);
        let sabe = self.sabe(&t.id);
        match t.secao {
            Secao::Dentro => self.ver_dentro(ui, id, corte.0, &g.itens),
            Secao::Variaveis => {
                cabeca(ui, corte.topo(34., 0.), "Valem para tudo o que está aqui dentro", id.with("variaveis"), &g.variaveis);
                let aviso = |_: &Linha| None;
                if (Tabela { segredo: true, aviso: &aviso, ..Tabela::nova("nome", "valor", &sabe) }).ver(ui, id.with("variaveis"), corte.0, &mut g.variaveis) {
                    let (id, v) = (t.id.clone(), g.variaveis);
                    self.mudar(|a| { let _ = a.no_mut(&id).and_then(No::grupo_mut).map(|g| g.variaveis = v); });
                }
            }
            Secao::Acesso => {
                let linhagem = self.arvore().linhagem(&t.id);
                let (de, dono) = auth::herdada(&linhagem);
                let herdada = de.map(|a| (dono.trim_start_matches("da ").to_owned(), a.tipo().nome().to_owned()));
                let pai = linhagem.last().map(|n| n.id.clone());
                let mut tela = acesso::Tela { sabe: &sabe, herdada, guardar: None, abrir_dono: false, grupo: true };
                let mut mudou = tela.ver(ui, id.with("acesso"), corte.0, &mut g.auth);
                if let (true, Some(p)) = (tela.abrir_dono, pai) {
                    self.logo(move |a| a.abrir_grupo(&p));
                }
                if let Some(campos) = tela.guardar {
                    self.levar_ao_cofre(&mut g.auth, &campos, &nome);
                    mudou = true;
                }
                if mudou {
                    let (id, v) = (t.id.clone(), g.auth);
                    self.mudar(|a| { let _ = a.no_mut(&id).and_then(No::grupo_mut).map(|g| g.auth = v); });
                }
            }
        }
    }

    fn ver_dentro(&mut self, ui: &mut Ui, id: Id, onde: Rect, itens: &[No]) {
        let c = cores();
        if itens.is_empty() {
            pecas::dentro(ui, onde, |ui| vazio(ui, Icone::Pasta, "Nada aqui ainda", "Crie um request, ou arraste um da lateral para cá.", |_| {}));
            return;
        }
        let ultimo: std::collections::HashMap<&str, _> = self.ws.iter().flat_map(|w| w.historico.lista.iter().rev()).map(|r| (r.request.as_str(), (r.status, r.ok, r.quando))).collect();
        let mut abrir = None;
        let mut u = ui.new_child(UiBuilder::new().max_rect(onde.with_min_y(onde.top() + 6.)).layout(Layout::top_down(Align::Min)));
        pecas::linhas(&mut u, id.with("dentro"), 44., itens.len(), None, |ui, i, r| {
            let n = &itens[i];
            let resp = ui.interact(r.shrink2(vec2(8., 1.)), id.with(&n.id), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::ListItem, true, n.nome.as_str()));
            if resp.hovered() {
                ui.painter().rect_filled(r.shrink2(vec2(8., 1.)), 9, c.realce);
            }
            let p = ui.painter();
            let x = Rect::from_min_max(pos2(r.left() + 66., r.top()), pos2(r.right() - 20., r.bottom()));
            match n.como_request() {
                Some(q) => {
                    p.text(pos2(r.left() + 54., r.center().y), egui::Align2::RIGHT_CENTER, metodo_curto(&q.metodo), mono_forte(10.5), cor_do_metodo(&q.metodo));
                    let mut fim = x.right();
                    if let Some((status, ok, quando)) = ultimo.get(n.id.as_str()) {
                        fim = pecas::escrever_fim(p, x, &faz(quando / 1000), normal(12.), c.apagado) - 10.;
                        let (t, tom) = if *ok { (status.to_string(), tom_do_status(*status)) } else { ("erro".into(), c.ruim) };
                        fim -= pecas::largura_da_etiqueta(p, false, &t, 60.);
                        pecas::pintar_etiqueta(p, pos2(fim, r.center().y), None, &t, tom, 60.);
                    }
                    let nome = escrever(p, x.with_max_x(x.left() + (fim - x.left()) * 0.55), &n.nome, media(13.5), c.texto);
                    escrever(p, Rect::from_min_max(pos2(nome + 14., r.top()), pos2(fim - 14., r.bottom())), &q.url, mono(12.), c.apagado);
                }
                None => {
                    icones::pintar(p, Rect::from_min_size(pos2(r.left() + 36., r.top()), vec2(18., r.height())), Icone::Pasta, 16., c.suave);
                    pecas::escrever_fim(p, x, &quantos_requests(n.quantos()), normal(12.), c.apagado);
                    escrever(p, x.with_max_x(x.right() - 110.), &n.nome, media(13.5), c.texto);
                }
            }
            if resp.clicked() {
                abrir = Some(n.id.clone());
            }
        });
        if let Some(i) = abrir {
            self.pedir(Pedido::Abrir(i));
        }
    }
}
