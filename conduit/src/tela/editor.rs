//! O editor de um request: endereço, seções, e a resposta ao lado ou embaixo.
use super::{
    Conduit, Pedido,
    abas::cor_do_metodo,
    acesso,
    chegou::{Chegou, tempo},
    envios::Andamento,
    escrita::{Escrita, Folha, Sabe, por_cursor},
    json::Acao,
    resposta::{Feito, Quadro, rolar},
    tabela::{HEADERS, Tabela, arquivo_que_veio, cabeca, pedir_arquivo, valores_de_header},
    tecla_de,
};
use crate::nucleo::{
    auth, curl,
    envio::campos_do_formulario,
    json::{Erro, Json},
    modelo::{Conta, Linha, Modo, No, Regra, Request, TipoDeAuth, formulario_de, ler_linhas, ler_query, partir_url},
};
use base::{
    codigo::Linguagem,
    cor::{com_alfa, misturar},
    icones::{self, Icone},
    marcacao::{self, Marcado},
    moldura::{ComMoldura, Pedir, Pergunta},
    pecas::{self, Botao, Corte, Item, TomDoRecado, escrever, menu_do_botao, seletor, vazio},
    tema::{Tom, cores, forte, media, mono, mono_forte, normal},
    texto::{faz, plural, tamanho},
};
use egui::{Align, CursorIcon, Id, Key, Layout, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use serde_json::{Value, json};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
    sync::Arc,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
#[repr(u8)]
pub enum Secao {
    #[default]
    Params,
    Headers,
    Corpo,
    Acesso,
    Depois,
    Notas,
    Ajustes,
    Exemplos,
}

impl Secao {
    const TODAS: [Self; 8] = [Self::Params, Self::Headers, Self::Corpo, Self::Acesso, Self::Depois, Self::Notas, Self::Ajustes, Self::Exemplos];
    pub fn de(n: u64) -> Self {
        Self::TODAS.get(n as usize).copied().unwrap_or_default()
    }
}

pub struct Editor {
    pub id: String,
    pub nome: String,
    pub request: Request,
    salvo: Request,
    pub sujo: bool,
    /// Não está em nenhuma collection.
    pub solto: bool,
    /// Como está escrito na barra, com a query.
    pub url: String,
    pub secao: Secao,
    pub envio: Option<Andamento>,
    pub quadro: Quadro,
    /// Variáveis sem valor que seguraram o último envio.
    pub faltam: Vec<String>,
    pub focar_url: bool,
    formulario: Vec<Linha>,
    formulario_de: Option<String>,
    conferido: (u64, Option<Erro>),
    notas_prontas: Option<(String, Marcado)>,
    editando_notas: bool,
    exemplo: Option<usize>,
}

impl Editor {
    pub fn novo(id: &str, nome: &str, mut r: Request) -> Self {
        // Uma query escrita direto na url do arquivo aparece na lista, sem contar como mudança.
        r.separar_query();
        let secao = if matches!(r.corpo.modo, Modo::Nenhum) { Secao::Params } else { Secao::Corpo };
        Self {
            id: id.into(),
            nome: nome.into(),
            url: r.url_inteira(),
            salvo: r.clone(),
            request: r,
            sujo: false,
            solto: false,
            secao,
            envio: None,
            quadro: Quadro::default(),
            faltam: vec![],
            focar_url: false,
            formulario: vec![],
            formulario_de: None,
            conferido: (0, None),
            notas_prontas: None,
            editando_notas: false,
            exemplo: None,
        }
    }

    pub fn conferir(&mut self) {
        self.sujo = self.solto || self.request.retrato() != self.salvo.retrato();
    }

    /// Põe outro conteúdo, por salvar.
    pub fn trocar(&mut self, mut r: Request) {
        r.separar_query();
        self.url = r.url_inteira();
        self.request = r;
        self.formulario_de = None;
        self.conferir();
    }

    pub fn salvou(&mut self) {
        self.salvo = self.request.clone();
        self.solto = false;
        self.sujo = false;
    }

    pub fn descartar(&mut self) {
        let r = self.salvo.clone();
        self.trocar(r);
    }

    /// O arquivo mudou. Quem não mexeu nele recebe o novo, quem mexeu continua com o seu.
    pub fn acompanhar(&mut self, nome: String, mut r: Request) {
        r.separar_query();
        self.nome = nome;
        self.request.favorito = r.favorito;
        self.request.exemplos.clone_from(&r.exemplos);
        if !self.sujo && self.request.retrato() != r.retrato() {
            self.salvo = r.clone();
            self.trocar(r);
        } else {
            self.salvo = r;
            self.conferir();
        }
    }

    /// A barra manda nos params ligados. Os desligados ficam onde estão.
    fn url_mudou(&mut self) {
        let (base, query) = partir_url(&self.url);
        self.request.url = base;
        let mut novos = ler_query(&query.unwrap_or_default()).into_iter();
        let mut v = Vec::new();
        for l in self.request.params.drain(..) {
            if !l.ligada || l.chave.trim().is_empty() {
                v.push(l);
            } else if let Some(n) = novos.next() {
                v.push(Linha { chave: n.chave, valor: n.valor, ..l });
            }
        }
        v.retain(|l| !l.vazia());
        v.extend(novos);
        self.request.params = v;
    }

    pub fn params_mudaram(&mut self) {
        self.url = self.request.url_inteira();
    }

    /// Troca tudo pelo que veio de um comando, guardando nome, notas e regras.
    pub fn colar(&mut self, r: Request) {
        let antes = std::mem::take(&mut self.request);
        self.trocar(Request { docs: antes.docs, regras: antes.regras, exemplos: antes.exemplos, favorito: antes.favorito, ..r });
    }
}

// ---- seções com fio embaixo ----

pub struct Fio<'a, T> {
    pub valor: T,
    nome: &'a str,
    marca: Option<(String, Tom)>,
    ponto: bool,
}

impl<'a, T> Fio<'a, T> {
    pub fn novo(valor: T, nome: &'a str) -> Self {
        Self { valor, nome, marca: None, ponto: false }
    }
    pub fn conta(mut self, n: usize) -> Self {
        self.marca = (n > 0).then(|| (n.to_string(), cores().neutro));
        self
    }
    pub fn texto(mut self, t: String, tom: Tom) -> Self {
        self.marca = Some((t, tom));
        self
    }
    /// Um ponto dizendo que há algo dentro.
    pub fn ponto(mut self, sim: bool) -> Self {
        self.ponto = sim;
        self
    }
}

/// As seções de uma tela, com um fio embaixo da escolhida. As que não cabem vão para um menu.
pub fn secoes<T: Copy + PartialEq>(ui: &mut Ui, id: Id, onde: Rect, valor: &mut T, lista: &[Fio<'_, T>]) -> bool {
    let c = cores();
    let p = ui.painter().clone();
    p.hline(onde.x_range(), onde.bottom() - 0.5, Stroke::new(1., c.linha));
    let larguras: Vec<f32> = lista
        .iter()
        .map(|f| {
            let l = |t: &str, fonte| p.layout_no_wrap(t.to_owned(), fonte, c.texto).size().x;
            l(f.nome, media(13.)) + f.marca.as_ref().map_or(0., |(t, _)| l(t, forte(11.)) + 14.) + if f.ponto { 10. } else { 0. } + 20.
        })
        .collect();
    let livre = onde.width() - 16.;
    let cabem_todas = larguras.iter().sum::<f32>() <= livre;
    let atual = lista.iter().position(|f| f.valor == *valor).unwrap_or(0);
    let mut dentro: Vec<usize> = Vec::new();
    let mut soma = if cabem_todas { 0. } else { 34. + larguras[atual] };
    for (i, l) in larguras.iter().enumerate() {
        if cabem_todas || i == atual || soma + l <= livre {
            if i != atual || cabem_todas {
                soma += l;
            }
            dentro.push(i);
        }
    }
    let mut mudou = false;
    let mut x = onde.left() + 8.;
    for i in &dentro {
        let f = &lista[*i];
        let r = Rect::from_min_size(pos2(x, onde.top()), vec2(larguras[*i], onde.height()));
        x = r.right();
        let resp = ui.interact(r, id.with(i), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let esta = *i == atual;
        resp.widget_info(|| egui::WidgetInfo::selected(egui::accesskit::Role::Tab, true, esta, f.nome));
        if resp.clicked() && !esta {
            *valor = f.valor;
            mudou = true;
        }
        let t = ui.ctx().animate_bool_with_time(resp.id.with("sobre"), resp.hovered() || esta, 0.09);
        let mut fim = escrever(&p, Rect::from_min_max(pos2(r.left() + 10., r.top()), r.max), f.nome, media(13.), misturar(c.suave, c.texto, t));
        if let Some((m, tom)) = &f.marca {
            let g = p.layout_no_wrap(m.clone(), forte(11.), tom.texto);
            let q = Rect::from_min_size(pos2(fim + 5., r.center().y - 8.), vec2(g.size().x + 9., 16.));
            p.rect_filled(q, 8, tom.fundo);
            fim = q.right();
            p.galley(pos2(q.left() + 4.5, q.center().y - g.size().y / 2.), g, tom.texto);
        }
        if f.ponto {
            p.circle_filled(pos2(fim + 7., r.center().y), 3., c.destaque);
        }
    }
    if !cabem_todas {
        let r = Rect::from_min_size(pos2(onde.right() - 36., onde.center().y - 14.), vec2(28., 28.));
        pecas::dentro(ui, r, |ui| {
            let b = Botao::so_icone(Icone::Opcoes, "Mais seções").leve().altura(28.).ver(ui);
            menu_do_botao(&b, 200., |m| {
                for (i, f) in lista.iter().enumerate().filter(|(i, _)| !dentro.contains(i)) {
                    if m.com(Item::novo(None, f.nome).detalhe(f.marca.as_ref().map_or("", |m| m.0.as_str()))) {
                        *valor = lista[i].valor;
                        mudou = true;
                    }
                }
            });
        });
    }
    // O fio desliza até a escolhida.
    let i = lista.iter().position(|f| f.valor == *valor).unwrap_or(0);
    if let Some(k) = dentro.iter().position(|d| *d == i) {
        let esquerda = 8. + dentro[..k].iter().map(|d| larguras[*d]).sum::<f32>();
        let a = ui.ctx().animate_value_with_time(id.with("fio"), esquerda + 10., 0.12);
        let l = ui.ctx().animate_value_with_time(id.with("largura"), larguras[i] - 20., 0.12);
        p.rect_filled(Rect::from_min_size(pos2(onde.left() + a, onde.bottom() - 2.5), vec2(l, 2.5)), 1, c.destaque);
    }
    mudou
}

const METODOS: [&str; 7] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];

impl Conduit {
    pub fn ver_editor(&mut self, ui: &mut Ui, onde: Rect, chave: u64, e: &mut Editor) {
        e.conferir();
        let sabe = self.sabe(&e.id);
        let mut corte = Corte(onde);
        self.cabeca_do_editor(ui, corte.topo(44., 0.).shrink2(vec2(14., 0.)), chave, e);
        self.barra_de_endereco(ui, corte.topo(44., 0.).shrink2(vec2(12., 0.)), chave, e, &sabe);
        corte.topo(8., 0.);
        if !e.faltam.is_empty() {
            self.avisar_faltas(ui, corte.topo(48., 0.).shrink2(vec2(12., 3.)), chave, e);
        }
        ui.painter().hline(corte.0.x_range(), corte.0.top(), Stroke::new(1., cores().linha));
        let area = corte.0;
        // Numa janela estreita, lado a lado não daria para ler nenhum dos dois.
        let em_pe = self.ajustes.em_pe || area.width() < 700.;
        let (pedido, resposta);
        let c = cores();
        if em_pe {
            let mut alto = area.height() * self.ajustes.divisao.1;
            let vao = Rect::from_min_max(pos2(area.left(), area.top() + alto - 3.), pos2(area.right(), area.top() + alto + 3.));
            pecas::divisoria(ui, "divisao-em-pe", vao, &mut alto, 110.0..=(area.height() - 140.).max(111.), area.height() * 0.45, false);
            self.ajustes.divisao.1 = (alto / area.height().max(1.)).clamp(0.1, 0.9);
            pedido = area.with_max_y(area.top() + alto);
            resposta = area.with_min_y(area.top() + alto);
            ui.painter().hline(area.x_range(), pedido.bottom(), Stroke::new(1., c.linha));
        } else {
            let mut largo = area.width() * self.ajustes.divisao.0;
            let vao = Rect::from_min_max(pos2(area.left() + largo - 3., area.top()), pos2(area.left() + largo + 3., area.bottom()));
            pecas::divisoria(ui, "divisao", vao, &mut largo, 300.0..=(area.width() - 320.).max(301.), area.width() * 0.5, false);
            self.ajustes.divisao.0 = (largo / area.width().max(1.)).clamp(0.15, 0.85);
            pedido = area.with_max_x(area.left() + largo);
            resposta = area.with_min_x(area.left() + largo + 1.);
            ui.painter().vline(pedido.right(), area.y_range(), Stroke::new(1., c.linha));
        }
        self.ver_pedido(ui, pedido, chave, e, &sabe);
        self.ver_resposta(ui, resposta, chave, e);
    }

    fn cabeca_do_editor(&mut self, ui: &mut Ui, r: Rect, chave: u64, e: &mut Editor) {
        let c = cores();
        pecas::do_fim(ui, r, |ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            let b = Botao::so_icone(Icone::OpcoesEmPe, "Mais ações do request").leve().altura(30.).ver(ui);
            menu_do_botao(&b, 270., |m| {
                let solto = e.solto.then_some("Salve primeiro");
                if m.com(Item::novo(Icone::Editar, "Renomear").atalho(tecla_de(&Pedido::Renomear))) {
                    self.pedir(Pedido::Renomear);
                }
                if m.com(Item::novo(Icone::Copiar, "Duplicar").atalho(tecla_de(&Pedido::Duplicar))) {
                    self.pedir(Pedido::Duplicar);
                }
                if m.com(Item::novo(Icone::Terminal, "Copiar como cURL").atalho(tecla_de(&Pedido::CopiarCurl))) {
                    self.pedir(Pedido::CopiarCurl);
                }
                if m.com(Item::novo(Icone::Colar, "Colar um cURL aqui").atalho(tecla_de(&Pedido::ColarCurl))) {
                    self.pedir(Pedido::ColarCurl);
                }
                m.separar();
                if m.com(Item::novo(Icone::Desfazer, "Desfazer o que não foi salvo").desligado_se((e.solto || !e.sujo).then_some("Nada mudou"))) {
                    let (antes, nome) = (e.request.clone(), e.nome.clone());
                    e.descartar();
                    self.dizer_com(TomDoRecado::Info, format!("{nome} voltou ao que estava salvo."), "Refazer", move |a| { let _ = a.editor_de(chave).map(|e| e.trocar(antes)); });
                }
                if m.com(Item::novo(Icone::Pasta, "Mostrar o arquivo").desligado_se(solto)) {
                    self.mostrar_arquivo(&e.id);
                }
                m.separar();
                if m.com(Item::novo(Icone::Lixeira, "Excluir").perigo().desligado_se(solto)) {
                    self.pedir(Pedido::Excluir);
                }
            });
            if Botao::so_icone(Icone::ArquivoCodigo, "Gerar código").leve().altura(30.).atalho(tecla_de(&Pedido::Codigo)).ver(ui).clicked() {
                self.pedir(Pedido::Codigo);
            }
            let nome = if self.ajustes.em_pe { "Pôr a resposta ao lado" } else { "Pôr a resposta embaixo" };
            if Botao::so_icone(if self.ajustes.em_pe { Icone::Colunas } else { Icone::Linhas }, nome).leve().altura(30.).atalho(tecla_de(&Pedido::EmPe)).ver(ui).clicked() {
                self.ajustes.em_pe = !self.ajustes.em_pe;
            }
            if !e.solto && Botao::so_icone(Icone::Estrela, if e.request.favorito { "Tirar dos favoritos" } else { "Marcar como favorito" }).leve().altura(30.).ativo(e.request.favorito).atalho(tecla_de(&Pedido::Favorito)).ver(ui).clicked() {
                self.pedir(Pedido::Favorito);
            }
            if e.sujo && Botao::novo(if e.solto { "Salvar em uma collection" } else { "Salvar" }).pequeno().altura(30.).atalho(tecla_de(&Pedido::Salvar)).ver(ui).clicked() {
                self.pedir(Pedido::Salvar);
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let livre = ui.available_rect_before_wrap();
                let p = ui.painter().clone();
                let mut x = livre.left();
                let pais: Vec<(String, String)> = self.arvore().linhagem(&e.id).iter().map(|n| (n.id.clone(), n.nome.clone())).collect();
                for (i, (id, nome)) in pais.iter().enumerate() {
                    let g = pecas::cortado(&p, nome, normal(13.), c.suave, 150.);
                    let q = Rect::from_min_size(pos2(x, livre.top()), vec2(g.size().x, livre.height()));
                    if q.right() > livre.left() + livre.width() * 0.55 {
                        break;
                    }
                    let resp = ui.interact(q, ui.scope_id().with(("pai", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    p.galley(pos2(q.left(), q.center().y - g.size().y / 2.), g, if resp.hovered() { c.texto } else { c.suave });
                    if resp.clicked() {
                        let id = id.clone();
                        self.logo(move |a| a.abrir_grupo(&id));
                    }
                    x = q.right() + 5.;
                    icones::pintar(&p, Rect::from_min_size(pos2(x, livre.top()), vec2(10., livre.height())), Icone::SetaDireita, 10., c.apagado);
                    x += 15.;
                }
                let nome = livre.with_min_x(x);
                let fim = escrever(&p, nome, &e.nome, forte(15.), c.texto);
                let resp = ui.interact(nome.with_max_x(fim), ui.scope_id().with("nome"), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Heading, true, e.nome.as_str()));
                if resp.double_clicked() {
                    self.pedir(Pedido::Renomear);
                }
                pecas::dica(resp, "Clique duas vezes para renomear", None);
            });
        });
    }

    fn barra_de_endereco(&mut self, ui: &mut Ui, r: Rect, chave: u64, e: &mut Editor, sabe: &Sabe) {
        let c = cores();
        let enviando = e.envio.is_some();
        let botao = 118.;
        let caixa = Rect::from_min_max(pos2(r.left(), r.top() + 1.), pos2(r.right() - botao - 8., r.bottom() - 1.));
        let id = Id::unique(("url", chave));
        let foco = ui.memory(|m| m.has_focus(id));
        let t = ui.ctx().animate_bool_with_time(id.with("borda"), foco, 0.1);
        ui.painter().rect(caixa, 11, if c.escuro { misturar(c.painel, c.fundo, 0.5) } else { misturar(c.painel, c.fundo, 0.35) }, Stroke::new(1. + 0.5 * t, misturar(c.linha_forte, c.destaque, t)), egui::StrokeKind::Inside);
        // O método, com o menu dele.
        let cor = cor_do_metodo(&e.request.metodo);
        let g = pecas::cortado(ui.painter(), &e.request.metodo, mono_forte(12.5), cor, 90.);
        let m = Rect::from_min_size(caixa.min, vec2((g.size().x + 40.).max(84.), caixa.height()));
        let resp = ui.interact(m, id.with("metodo"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::ComboBox, true, format!("Método {}", e.request.metodo)));
        if resp.hovered() {
            ui.painter().rect_filled(m.shrink(4.), 8, com_alfa(cor, 0.12));
        }
        ui.painter().galley(pos2(m.left() + 14., m.center().y - g.size().y / 2.), g, cor);
        icones::pintar(ui.painter(), Rect::from_center_size(pos2(m.right() - 13., m.center().y), vec2(12., 12.)), Icone::SetaBaixo, 11., c.apagado);
        ui.painter().vline(m.right(), caixa.shrink(10.).y_range(), Stroke::new(1., c.linha));
        menu_do_botao(&resp, 180., |menu| {
            for x in METODOS {
                if menu.com(Item::novo(None, x).marcado(e.request.metodo == x)) {
                    e.request.metodo = x.into();
                }
            }
            menu.separar();
            if menu.item(Icone::Editar, "Outro") {
                self.mostrar(Pedir::novo("Outro método", "Método", "Usar").valor(e.request.metodo.clone()).conferir(|t| (!t.trim().chars().all(|c| c.is_ascii_alphabetic() || c == '-')).then(|| "Só letras, sem acento.".into())).pronto(move |a: &mut Self, t, _| {
                    if let Some(e) = a.editor_de(chave) {
                        e.request.metodo = t.trim().to_uppercase();
                    }
                }));
            }
        });
        let campo = Rect::from_min_max(pos2(m.right() + 12., caixa.top() + 1.), pos2(caixa.right() - 10., caixa.bottom() - 1.));
        let s = Escrita::nova(&mut e.url, "https://servidor/caminho, ou cole um cURL aqui", sabe).nome("Endereço").fonte(mono(13.5)).ver(ui, id, campo);
        if s.mudou {
            if curl::parece(&e.url) {
                let texto = std::mem::take(&mut e.url);
                self.colar_comando(chave, e, &texto);
            } else {
                e.url_mudou();
            }
        }
        if std::mem::take(&mut e.focar_url) {
            por_cursor(ui.ctx(), id, e.url.chars().count());
        }
        if s.entrou {
            self.logo(move |a| a.enviar(chave, false));
        }
        let b = Rect::from_min_max(pos2(r.right() - botao, r.top() + 1.), pos2(r.right(), r.bottom() - 1.));
        pecas::dentro(ui, b, |ui| {
            if enviando {
                if Botao::novo("Cancelar").icone(Icone::Parar).altura(42.).minimo(botao).atalho(tecla_de(&Pedido::Parar)).ver(ui).clicked()
                    && let Some(x) = &e.envio
                {
                    x.parar.agora();
                }
            } else if Botao::novo("Enviar").icone(Icone::Enviar).principal().altura(42.).minimo(botao).atalho(tecla_de(&Pedido::Enviar)).ver(ui).clicked() {
                self.logo(move |a| a.enviar(chave, false));
            }
        });
    }

    /// Um comando colado na barra vira o request inteiro.
    pub fn colar_comando(&mut self, chave: u64, e: &mut Editor, texto: &str) {
        match curl::ler(texto) {
            Ok(l) => {
                let antes = e.request.clone();
                e.colar(l.request);
                let mut t = format!("Li o comando: {}.", curl::resumo(&e.request));
                if !l.ignorados.is_empty() {
                    t.push_str(&format!(" Deixei de fora {}.", l.ignorados.join(", ")));
                }
                self.dizer_com(TomDoRecado::Certo, t, "Desfazer", move |a| { let _ = a.editor_de(chave).map(|e| e.trocar(antes)); });
            }
            Err(m) => {
                e.url = texto.lines().next().unwrap_or_default().into();
                e.url_mudou();
                self.dizer(TomDoRecado::Aviso, format!("Não entendi o comando: {m}"));
            }
        }
    }

    fn avisar_faltas(&mut self, ui: &mut Ui, r: Rect, chave: u64, e: &mut Editor) {
        let c = cores();
        let faltam = e.faltam.clone();
        let texto = format!("Sem valor aqui: {}.", faltam.iter().take(4).cloned().collect::<Vec<_>>().join(", ") + if faltam.len() > 4 { " e outras" } else { "" });
        pecas::dentro(ui, r, |ui| {
            pecas::faixa(ui, c.aviso, Icone::Alerta, &texto, |ui| {
                if Botao::so_icone(Icone::Fechar, "Fechar o aviso").leve().pequeno().ver(ui).clicked() {
                    e.faltam.clear();
                }
                if Botao::novo("Enviar assim mesmo").leve().pequeno().ver(ui).clicked() {
                    self.logo(move |a| a.enviar(chave, true));
                }
                if Botao::novo("Definir").pequeno().ver(ui).clicked() {
                    self.definir_variavel(&faltam[0], Some(chave));
                }
            });
        });
    }

    fn ver_pedido(&mut self, ui: &mut Ui, onde: Rect, chave: u64, e: &mut Editor, sabe: &Sabe) {
        let c = cores();
        let r = &e.request;
        let quantos = |v: &[Linha]| crate::nucleo::modelo::ativas(v).count();
        let mut lista = vec![
            Fio::novo(Secao::Params, "Params").conta(quantos(&r.params)),
            Fio::novo(Secao::Headers, "Headers").conta(quantos(&r.headers)),
            Fio::novo(Secao::Corpo, "Corpo").ponto(r.corpo.modo != Modo::Nenhum),
            Fio::novo(Secao::Acesso, "Acesso").ponto(!matches!(r.auth.tipo(), TipoDeAuth::Herdar | TipoDeAuth::Nenhuma)),
            Fio::novo(Secao::Depois, "Depois").conta(r.regras.len()),
            Fio::novo(Secao::Notas, "Notas").ponto(!r.docs.trim().is_empty()),
            Fio::novo(Secao::Ajustes, "Ajustes").ponto(!r.ajustes.conferir || !r.ajustes.seguir || r.ajustes.limite > 0.),
        ];
        if !r.exemplos.is_empty() {
            lista.push(Fio::novo(Secao::Exemplos, "Exemplos").conta(r.exemplos.len()));
        } else if e.secao == Secao::Exemplos {
            e.secao = Secao::Params;
        }
        let mut corte = Corte(onde);
        secoes(ui, Id::unique(("secoes", chave)), corte.topo(36., 0.), &mut e.secao, &lista);
        let id = Id::unique(("secao", chave, e.secao));
        let dentro = corte.0;
        match e.secao {
            Secao::Params => {
                let mut k = Corte(dentro);
                cabeca(ui, k.topo(32., 0.), "Vão no endereço, depois do ?", id, &e.request.params);
                if Tabela::nova("nome", "valor", sabe).ver(ui, id, k.0, &mut e.request.params) {
                    e.params_mudaram();
                }
            }
            Secao::Headers => {
                let mut k = Corte(dentro);
                cabeca(ui, k.topo(32., 0.), "Os automáticos aparecem em Enviado, na resposta", id, &e.request.headers);
                let aviso = |l: &Linha| (crate::nucleo::historico::sensivel(&l.chave) && l.ligada && !l.valor.trim().is_empty() && !l.valor.contains("{{")).then(|| "Esta credencial fica escrita no arquivo do request. Prefira uma variável secreta, ou a seção Acesso.".to_owned());
                Tabela { nomes: &HEADERS, valores: valores_de_header, aviso: &aviso, ..Tabela::nova("header", "valor", sabe) }.ver(ui, id, k.0, &mut e.request.headers);
            }
            Secao::Corpo => self.ver_corpo(ui, id, dentro, chave, e, sabe),
            Secao::Acesso => {
                let linhagem = self.arvore().linhagem(&e.id);
                let (de_cima, dono) = auth::herdada(&linhagem);
                let herdada = de_cima.map(|a| (dono.trim_start_matches("da ").to_owned(), a.tipo().nome().to_owned()));
                let id_do_dono = linhagem.iter().rev().find(|n| n.como_grupo().is_some_and(|g| g.auth.tipo() != TipoDeAuth::Herdar)).map(|n| n.id.clone());
                let mut t = acesso::Tela { sabe, herdada, guardar: None, abrir_dono: false, grupo: false };
                t.ver(ui, id, dentro, &mut e.request.auth);
                if let (true, Some(d)) = (t.abrir_dono, id_do_dono) {
                    self.logo(move |a| a.abrir_grupo(&d));
                }
                if let Some(campos) = t.guardar {
                    self.levar_ao_cofre(&mut e.request.auth, &campos, &e.nome);
                }
            }
            Secao::Depois => self.ver_regras(ui, id, dentro, e, sabe),
            Secao::Notas => self.ver_notas(ui, id, dentro, e),
            Secao::Ajustes => rolar(ui, id, dentro, |ui| {
                ui.set_max_width(ui.available_width().min(560.));
                ui.spacing_mut().item_spacing.y = 8.;
                let a = &mut e.request.ajustes;
                super::escrita::rotulo(ui, "Desistir depois de quantos segundos");
                let mut t = ui.data(|d| d.get_temp::<String>(id.with("limite"))).unwrap_or_else(|| if a.limite > 0. { a.limite.to_string() } else { String::new() });
                let resp = pecas::Campo::novo(&mut t, "sem limite").largura(160.).ver(ui);
                if resp.changed() {
                    a.limite = t.trim().replace(',', ".").parse::<f64>().ok().filter(|n| n.is_finite() && *n > 0.).unwrap_or(0.);
                    ui.data_mut(|d| d.insert_temp(id.with("limite"), t));
                } else if !resp.has_focus() {
                    ui.data_mut(|d| d.remove::<String>(id.with("limite")));
                }
                ui.add_space(6.);
                chave_com_texto(ui, &mut a.seguir, "Seguir redirecionamentos", "Quando o servidor mandar para outro endereço, vai atrás. Credenciais não vão para outro servidor.");
                chave_com_texto(ui, &mut a.conferir, "Conferir o certificado do servidor", "Desligue só para um servidor seu, de teste.");
                if !a.conferir {
                    pecas::faixa(ui, c.aviso, Icone::Alerta, "Sem conferir, alguém no caminho pode ler e trocar o que passa.", |_| {});
                }
            }),
            Secao::Exemplos => self.ver_exemplos(ui, id, dentro, chave, e),
        }
    }

    fn ver_corpo(&mut self, ui: &mut Ui, id: Id, onde: Rect, _chave: u64, e: &mut Editor, sabe: &Sabe) {
        let c = cores();
        let mut corte = Corte(onde);
        let topo = corte.topo(40., 0.).shrink2(vec2(10., 5.));
        let corpo = &mut e.request.corpo;
        let mut arrumar = None;
        pecas::em_fila(ui, topo, |ui| {
            let novo = seletor(ui, "modo", None, corpo.modo.nome(), 170., |m| Modo::TODOS.into_iter().find(|x| m.com(Item::novo(None, x.nome()).marcado(*x == corpo.modo)))).flatten();
            if let Some(n) = novo {
                corpo.modo = n;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.;
                match corpo.modo {
                    Modo::Json | Modo::GraphQl => {
                        if Botao::novo("Arrumar").leve().pequeno().dica("Põe cada campo numa linha").ver(ui).clicked() {
                            arrumar = Some(true);
                        }
                        if Botao::novo("Apertar").leve().pequeno().dica("Tira espaços e quebras").ver(ui).clicked() {
                            arrumar = Some(false);
                        }
                    }
                    Modo::Formulario => Tabela::troca(ui, id.with("form"), &e.formulario),
                    Modo::Partes => Tabela::troca(ui, id.with("partes"), &corpo.partes),
                    _ => {}
                }
            });
        });
        if let Some(aberto) = arrumar {
            let alvo = if corpo.modo == Modo::GraphQl { &mut corpo.variaveis } else { &mut corpo.texto };
            if let Ok(j) = Json::ler_com_variaveis(alvo.clone()) {
                *alvo = if aberto { j.arrumado() } else { j.apertado() };
            } else if !alvo.trim().is_empty() {
                self.dizer(TomDoRecado::Aviso, "O JSON tem um erro. Corrija a linha marcada antes de arrumar.");
            }
        }
        match corpo.modo {
            Modo::Nenhum => {
                pecas::dentro(ui, corte.0, |ui| {
                    vazio(ui, Icone::Arquivo, "Vai sem corpo", "É o normal em GET e DELETE. Para mandar algo, escolha o tipo em cima.", |ui| {
                        if Botao::novo("Escrever um JSON").ver(ui).clicked() {
                            corpo.modo = Modo::Json;
                            por_cursor(ui.ctx(), id.with("json"), corpo.texto.chars().count());
                        }
                    });
                });
            }
            Modo::Json => {
                let pe = corte.base(26., 0.);
                let erro = conferir_json(&mut e.conferido, &corpo.texto);
                let f = Folha { lingua: Linguagem::do_nome("json"), sabe: Some(sabe), quebrar: self.ajustes.quebrar, dica: "{ }", nome: "Corpo em JSON", erro: erro.as_ref().map(|e| e.linha), ..Default::default() };
                f.ver(ui, id.with("json"), corte.0, &mut corpo.texto);
                estado_do_json(ui, id.with("json"), pe, &erro, &corpo.texto);
            }
            Modo::Texto => {
                let t = corpo.texto.trim_start();
                let lingua = if t.starts_with('<') { "xml" } else if t.starts_with(['{', '[']) { "json" } else { "" };
                let f = Folha { lingua: Linguagem::do_nome(lingua), sabe: Some(sabe), quebrar: self.ajustes.quebrar, dica: "XML, texto, CSV. O tipo vai pelo header Content-Type.", nome: "Corpo em texto", ..Default::default() };
                f.ver(ui, id.with("texto"), corte.0, &mut corpo.texto);
            }
            Modo::GraphQl => {
                let alto = corte.0.height();
                let mut baixo = Corte(corte.base((alto * 0.36).max(90.), 0.));
                let f = Folha { lingua: Linguagem::do_nome("graphql").or(Linguagem::do_nome("javascript")), sabe: Some(sabe), quebrar: self.ajustes.quebrar, dica: "query { }", nome: "Consulta GraphQL", ..Default::default() };
                f.ver(ui, id.with("graphql"), corte.0, &mut corpo.texto);
                let t = baixo.topo(28., 0.);
                ui.painter().hline(t.x_range(), t.top(), Stroke::new(1., c.linha));
                let erro = conferir_json(&mut e.conferido, &corpo.variaveis);
                escrever(ui.painter(), t.shrink2(vec2(14., 0.)), &erro.as_ref().map_or("Variáveis da consulta, em JSON".into(), |e| format!("Variáveis: linha {}, {}", e.linha, e.motivo)), normal(12.), if erro.is_some() { c.ruim.texto } else { c.suave });
                let f = Folha { lingua: Linguagem::do_nome("json"), sabe: Some(sabe), quebrar: self.ajustes.quebrar, dica: "{ }", nome: "Variáveis do GraphQL", erro: erro.map(|e| e.linha), ..Default::default() };
                f.ver(ui, id.with("variaveis"), baixo.0, &mut corpo.variaveis);
            }
            Modo::Formulario => {
                // O texto codificado é o que vai para o arquivo. A lista é só o jeito de editar.
                if e.formulario_de.as_ref() != Some(&corpo.texto) {
                    e.formulario = campos_do_formulario(&corpo.texto);
                    e.formulario.extend(ler_linhas(corpo.cru.get("formOff")).into_iter().map(|l| l.desligada(true)));
                    e.formulario_de = Some(corpo.texto.clone());
                }
                if Tabela::nova("campo", "valor", sabe).ver(ui, id.with("form"), corte.0, &mut e.formulario) {
                    corpo.texto = formulario_de(&e.formulario);
                    let fora: Vec<Value> = e.formulario.iter().filter(|l| !l.ligada && !l.vazia()).map(|l| json!({"key": l.chave, "value": l.valor})).collect();
                    if fora.is_empty() { drop(corpo.cru.shift_remove("formOff")) } else { drop(corpo.cru.insert("formOff".into(), fora.into())) }
                    e.formulario_de = Some(corpo.texto.clone());
                }
            }
            Modo::Partes => {
                Tabela { arquivo: true, ..Tabela::nova("campo", "valor", sabe) }.ver(ui, id.with("partes"), corte.0, &mut corpo.partes);
            }
            Modo::Arquivo => rolar(ui, id.with("arquivo"), corte.0, |ui| {
                ui.spacing_mut().item_spacing.y = 8.;
                pecas::paragrafo(ui, "O arquivo vai inteiro como corpo, sem mudar nada nele.", normal(13.), c.suave);
                Escrita::nova(&mut corpo.arquivo, "Caminho do arquivo", sabe).em_campo(ui, id.with("caminho"), 520.);
                ui.horizontal(|ui| {
                    if Botao::novo("Escolher arquivo").icone(Icone::Pasta).ver(ui).clicked() {
                        pedir_arquivo(ui, id);
                    }
                    if let Ok(m) = Path::new(&corpo.arquivo).metadata().map(|m| m.len()) {
                        pecas::linha(ui, tamanho(m), normal(12.5), c.suave);
                    } else if !corpo.arquivo.is_empty() && !corpo.arquivo.contains("{{") && Path::new(&corpo.arquivo).is_absolute() {
                        pecas::linha(ui, "Este arquivo não existe", normal(12.5), c.ruim.texto);
                    }
                });
                if let Some(p) = arquivo_que_veio(ui, id) {
                    corpo.arquivo = p;
                }
            }),
        }
    }

    fn ver_regras(&mut self, ui: &mut Ui, id: Id, onde: Rect, e: &mut Editor, sabe: &Sabe) {
        let c = cores();
        const ONDE: [&str; 7] = ["status", "tempo", "tamanho", "corpo", "header.", "cookie.", "data.token"];
        let conferidas = e.quadro.chegou.as_ref().map(|x| x.conferidas.clone()).unwrap_or_default();
        rolar(ui, id, onde, |ui| {
            pecas::paragrafo(ui, "O que fazer quando a resposta chega: guardar um pedaço dela numa variável, para o próximo request usar, ou conferir se veio como devia.", normal(12.5), c.suave);
            ui.add_space(8.);
            let mut tirar = None;
            for (i, r) in e.request.regras.iter_mut().enumerate() {
                let feita = conferidas.iter().find(|x| x.regra == *r);
                egui::Frame::new().fill(com_alfa(c.realce, 0.6)).corner_radius(10).inner_margin(8).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let largura = ui.available_width();
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.;
                        let resto = largura - 160. - 30. - 18.;
                        let com_alvo = r.conta != Conta::Existe;
                        Escrita::nova(&mut r.onde, "caminho, como data.token", sabe).nome("De onde").sugestoes(&ONDE).em_campo(ui, id.with(("onde", i)), if com_alvo { resto * 0.55 } else { resto + 6. });
                        let novo = seletor(ui, ("conta", i), None, r.conta.nome(), 154., |m| Conta::TODAS.into_iter().find(|x| m.com(Item::novo(None, x.nome()).marcado(*x == r.conta)))).flatten();
                        if let Some(n) = novo {
                            r.conta = n;
                        }
                        if com_alvo {
                            Escrita::nova(&mut r.alvo, if r.conta == Conta::Guardar { "nome da variável" } else { "valor" }, sabe).em_campo(ui, id.with(("alvo", i)), resto * 0.45);
                        }
                        if Botao::so_icone(Icone::Fechar, "Tirar esta regra").leve().altura(28.).ver(ui).clicked() {
                            tirar = Some(i);
                        }
                    });
                    if let Some(f) = feita {
                        ui.horizontal(|ui| {
                            icones::mostrar(ui, if f.certo { Icone::CertoRedondo } else { Icone::Erro }, 14., if f.certo { c.bom.texto } else { c.ruim.texto });
                            pecas::paragrafo(ui, format!("Na última resposta, {}", f.motivo), normal(12.), c.suave);
                        });
                    }
                });
                ui.add_space(4.);
            }
            if let Some(i) = tirar {
                e.request.regras.remove(i);
            }
            ui.horizontal(|ui| {
                if Botao::novo("Guardar numa variável").icone(Icone::Gaveta).pequeno().ver(ui).clicked() {
                    e.request.regras.push(Regra::default());
                }
                if Botao::novo("Conferir").icone(Icone::Certo).pequeno().ver(ui).clicked() {
                    e.request.regras.push(Regra { onde: "status".into(), conta: Conta::Igual, alvo: "200".into() });
                }
            });
            ui.add_space(8.);
            pecas::paragrafo(ui, "Além de um caminho no JSON, valem status, tempo, tamanho, corpo, header.Nome e cookie.nome. As variáveis guardadas valem até fechar o app e ganham de todas as outras.", normal(12.), c.apagado);
        });
    }

    fn ver_notas(&mut self, ui: &mut Ui, id: Id, onde: Rect, e: &mut Editor) {
        let mut corte = Corte(onde);
        let topo = corte.topo(38., 0.).shrink2(vec2(10., 5.));
        let vazias = e.request.docs.trim().is_empty();
        pecas::em_fila(ui, topo, |ui| {
            for (editar, nome) in [(false, "Ler"), (true, "Escrever")] {
                if Botao::novo(nome).leve().pequeno().ativo((e.editando_notas || vazias) == editar).ver(ui).clicked() {
                    e.editando_notas = editar;
                }
            }
        });
        if e.editando_notas || vazias {
            // Continua escrevendo mesmo se apagar tudo.
            let antes = vazias;
            Folha { lingua: Linguagem::do_nome("markdown"), dica: "O que este request faz, em markdown", nome: "Notas", ..Default::default() }.ver(ui, id.with("notas"), corte.0, &mut e.request.docs);
            if antes && !e.request.docs.trim().is_empty() {
                e.editando_notas = true;
            }
        } else {
            if e.notas_prontas.as_ref().is_none_or(|(t, _)| *t != e.request.docs) {
                e.notas_prontas = Some((e.request.docs.clone(), Marcado::ler(&e.request.docs)));
            }
            let m = &e.notas_prontas.as_ref().unwrap().1;
            rolar(ui, id.with("lidas"), corte.0, |ui| marcacao::ver(ui, m, 13.5));
        }
    }

    fn ver_exemplos(&mut self, ui: &mut Ui, id: Id, onde: Rect, chave: u64, e: &mut Editor) {
        let c = cores();
        let lista: Vec<(String, u16, String, u64)> = e.request.exemplos.iter().map(|x| (x["name"].as_str().unwrap_or("Exemplo").to_owned(), x["status"].as_u64().unwrap_or(0) as u16, x["savedAt"].as_str().unwrap_or_default().replace('T', " "), x["elapsedMs"].as_u64().unwrap_or(0))).collect();
        let (mut ver, mut tirar, mut renomear) = (None, None, None);
        let mut u = ui.new_child(UiBuilder::new().max_rect(onde.with_min_y(onde.top() + 6.)).layout(Layout::top_down(Align::Min)));
        pecas::linhas(&mut u, id, 48., lista.len(), None, |ui, i, r| {
            let (nome, status, quando, ms) = &lista[i];
            let resp = ui.interact(r.shrink2(vec2(8., 2.)), id.with(i), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::ListItem, true, nome.as_str()));
            if resp.hovered() || e.exemplo == Some(i) {
                ui.painter().rect_filled(r.shrink2(vec2(8., 2.)), 9, if e.exemplo == Some(i) { c.escolhido } else { c.realce });
            }
            let t = super::resposta::tom_do_status(*status);
            let q = pecas::pintar_etiqueta(ui.painter(), pos2(r.left() + 18., r.center().y), None, &status.to_string(), t, 60.);
            let x = Rect::from_min_max(pos2(q.right() + 12., r.top() + 7.), pos2(r.right() - 16., r.top() + 25.));
            escrever(ui.painter(), x, nome, media(13.5), c.texto);
            escrever(ui.painter(), x.translate(vec2(0., 17.)), &format!("{quando}, {}", tempo(*ms as f64)), normal(12.), c.suave);
            if resp.clicked() {
                ver = Some(i);
            }
            pecas::menu_de_contexto(&resp, |m| {
                if m.item(Icone::Editar, "Renomear") {
                    renomear = Some(i);
                }
                if m.com(Item::novo(Icone::Lixeira, "Excluir").perigo()) {
                    tirar = Some(i);
                }
            });
        });
        if let Some(i) = ver {
            e.exemplo = Some(i);
            e.quadro.trocar(Arc::new(Chegou::do_exemplo(&e.request.exemplos[i])));
        }
        if let Some(i) = renomear {
            self.mostrar(Pedir::novo("Renomear o exemplo", "Nome", "Renomear").valor(lista[i].0.clone()).pronto(move |a: &mut Self, t, _| a.mudar_exemplos(chave, |v| { let _ = v.get_mut(i).map(|x| x["name"] = t.trim().into()); })));
        }
        if let Some(i) = tirar {
            self.mostrar(Pergunta::nova("Excluir o exemplo", format!("{} sai deste request.", lista[i].0), "Excluir").perigo().sim(move |a: &mut Self, _| a.mudar_exemplos(chave, |v| if i < v.len() { drop(v.remove(i)) })));
        }
    }

    /// Exemplos gravam na hora, sem esperar o Salvar do request.
    pub fn mudar_exemplos(&mut self, chave: u64, f: impl FnOnce(&mut Vec<Value>)) {
        let Some(e) = self.editor_de(chave) else { return };
        f(&mut e.request.exemplos);
        let (id, novos, solto) = (e.id.clone(), e.request.exemplos.clone(), e.solto);
        e.exemplo = None;
        if !solto {
            self.mudar(|a| { let _ = a.no_mut(&id).and_then(No::request_mut).map(|r| r.exemplos = novos); });
        }
    }

    fn ver_resposta(&mut self, ui: &mut Ui, onde: Rect, chave: u64, e: &mut Editor) {
        let c = cores();
        if e.envio.is_some() {
            self.ver_andamento(ui, onde, e);
            return;
        }
        if e.quadro.chegou.is_none() {
            // Um GET que já foi enviado antes mostra a última resposta sem pedir de novo.
            let ultimo = self.ws.as_ref().and_then(|w| w.historico.lista.iter().find(|r| r.request == e.id && !e.id.is_empty())).cloned();
            pecas::dentro(ui, onde, |ui| {
                let texto = match &ultimo {
                    Some(u) => format!("O último envio foi {}, com {}.", faz(u.quando / 1000), if u.erro.is_empty() { u.status.to_string() } else { "erro".into() }),
                    None => format!("Aperte {} ou Enter no endereço.", tecla_de(&Pedido::Enviar)),
                };
                vazio(ui, Icone::Enviar, "A resposta aparece aqui", &texto, |ui| {
                    if let Some(u) = &ultimo
                        && Botao::novo("Ver a última resposta").icone(Icone::Historico).ver(ui).clicked()
                    {
                        let id = u.id.clone();
                        self.logo(move |a| {
                            if let Some(v) = a.ws.as_ref().and_then(|w| w.historico.abrir_um(&id))
                                && let Some(e) = a.editor_de(chave)
                            {
                                e.quadro.trocar(Arc::new(Chegou::do_historico(&v)));
                            }
                        });
                    }
                });
            });
            return;
        }
        let id = Id::unique(("resposta", chave));
        let feitos = e.quadro.ver(ui, id, onde, &mut self.ajustes.quebrar, true);
        let _ = c;
        for f in feitos {
            self.fazer_da_resposta(chave, e, f);
        }
    }

    fn fazer_da_resposta(&mut self, chave: u64, e: &mut Editor, f: Feito) {
        let Some(c) = e.quadro.chegou.clone() else { return };
        match f {
            Feito::Json(Acao::Guardar { caminho, nome }) => {
                let nome: String = base::texto::sem_acento(&nome).chars().map(|c| if c.is_alphanumeric() || c == '_' { c } else { '_' }).collect();
                self.mostrar(Pedir::novo("Guardar numa variável", "Nome da variável", "Guardar").icone(Icone::Gaveta).texto(format!("A cada envio, {caminho} vai para esta variável, e os outros requests podem usar.")).valor(nome).pronto(move |a: &mut Self, t, _| {
                    let t = t.trim().to_owned();
                    let mut agora = None;
                    if let Some(e) = a.editor_de(chave) {
                        agora = e.quadro.chegou.as_ref().and_then(|c| c.json.as_ref()).and_then(|j| j.buscar(&caminho).ok()?.first().map(|n| j.valor(*n)));
                        e.request.regras.push(Regra { onde: caminho.clone(), conta: Conta::Guardar, alvo: t.clone() });
                    }
                    if let Some(v) = agora {
                        a.por_na_execucao(&t, &v);
                        a.dizer(TomDoRecado::Certo, format!("{t} já vale com o valor desta resposta. Salve o request para guardar a regra."));
                    }
                }));
            }
            Feito::Json(Acao::Conferir { caminho, valor }) => {
                e.request.regras.push(Regra { onde: caminho.clone(), conta: Conta::Igual, alvo: valor });
                e.secao = Secao::Depois;
                self.dizer(TomDoRecado::Certo, format!("No próximo envio, {caminho} é conferido."));
            }
            Feito::Exemplo => {
                let nome = format!("{} {}", c.status, c.motivo_ou_nome());
                self.mostrar(Pedir::novo("Guardar como exemplo", "Nome", "Guardar").icone(Icone::Alfinete).texto("A resposta fica dentro do request, com as credenciais escondidas.").valor(nome).pronto(move |a: &mut Self, t, _| {
                    let v = c.para_exemplo(t.trim());
                    a.mudar_exemplos(chave, move |x| x.push(v));
                    a.dizer(TomDoRecado::Certo, "Guardado na seção Exemplos.");
                }));
            }
            Feito::Tentar => self.logo(move |a| a.enviar(chave, false)),
            Feito::SemConferir => {
                e.request.ajustes.conferir = false;
                self.logo(move |a| a.enviar(chave, false));
            }
            Feito::Depois => e.secao = Secao::Depois,
            f => self.fazer_do_quadro(&c, f),
        }
    }

    /// O que vale para qualquer resposta à vista, do editor ou do histórico.
    pub fn fazer_do_quadro(&mut self, c: &Arc<Chegou>, f: Feito) {
        match f {
            Feito::Copiar(t) | Feito::Json(Acao::Copiar(t)) => {
                let n = t.len();
                self.copiar(&t, &if n > 2000 { format!("Copiado, {}.", tamanho(n as u64)) } else { "Copiado.".into() });
            }
            Feito::Rastro(t) => self.copiar(&t, "Id de rastreio copiado."),
            Feito::Json(Acao::Abrir(url)) => self.logo(move |a| {
                let mut r = Request::novo("GET", &url);
                r.separar_query();
                a.abrir_solto("Do link", r);
            }),
            Feito::Json(Acao::Ver { caminho, valor }) => self.mostrar(base::moldura::Texto::novo(if caminho.is_empty() { "Valor".into() } else { caminho }, valor)),
            Feito::Salvar => self.salvar_corpo(c.clone()),
            Feito::Comparar => self.comecar_a_comparar(c.clone()),
            Feito::Cookies => self.pedir(Pedido::Cookies),
            _ => {}
        }
    }

    fn salvar_corpo(&mut self, c: Arc<Chegou>) {
        let nome = c.arquivo();
        self.tarefas.fazer(
            move || {
                let p = base::sistema::escolher::onde_salvar("Salvar o corpo da resposta", Some(&base::sistema::downloads()), &nome, &[])?;
                Some(std::fs::write(&p, &c.corpo).map(|()| p).map_err(|e| e.to_string()))
            },
            |a, r| match r {
                Some(Ok(p)) => {
                    let onde = p.clone();
                    a.dizer_com(TomDoRecado::Certo, format!("Salvo em {}.", base::sistema::curto(&p)), "Mostrar", move |_| { let _ = base::sistema::mostrar_na_pasta(&onde); });
                }
                Some(Err(e)) => a.dizer_erro("Não consegui salvar", &e),
                None => {}
            },
        );
    }

    fn ver_andamento(&mut self, ui: &mut Ui, onde: Rect, e: &mut Editor) {
        let c = cores();
        let Some(x) = &e.envio else { return };
        let desde = x.inicio.elapsed();
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        let vivo = x.vivo.lock().unwrap();
        // Quem responde na hora não precisa de uma tela de espera piscando.
        if desde.as_millis() < 160 && vivo.dados.is_empty() {
            return;
        }
        let mut corte = Corte(onde);
        let topo = corte.topo(74., 0.);
        pecas::em_fila(ui, topo.shrink2(vec2(16., 14.)), |ui| {
            pecas::girando(ui, 20.);
            ui.add_space(4.);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.;
                pecas::linha(ui, if vivo.status > 0 { format!("{} e recebendo", vivo.status) } else { vivo.fase.nome().to_owned() }, media(14.), c.texto);
                let mut t = tempo(desde.as_millis() as f64);
                if vivo.recebido > 0 {
                    t.push_str(&format!(", {}", tamanho(vivo.recebido)));
                } else if vivo.enviado.1 > 0 {
                    t.push_str(&format!(", {} de {}", tamanho(vivo.enviado.0), tamanho(vivo.enviado.1)));
                }
                pecas::linha(ui, t, normal(12.5), c.suave);
            });
        });
        let (feito, tudo) = if vivo.recebido > 0 { (vivo.recebido, vivo.esperado) } else { vivo.enviado };
        if tudo > 0 {
            let r = corte.topo(8., 0.).shrink2(vec2(16., 0.));
            pecas::dentro(ui, r, |ui| pecas::progresso(ui, Some((feito as f32 / tudo as f32).min(1.)), r.width()));
        }
        if !vivo.dados.is_empty() && vivo.texto {
            // Um fluxo de eventos aparece enquanto chega, com o fim sempre à vista.
            let t = String::from_utf8_lossy(&vivo.dados).into_owned();
            drop(vivo);
            let mut u = ui.new_child(UiBuilder::new().max_rect(corte.0).layout(Layout::top_down(Align::Min)));
            u.set_clip_rect(ui.clip_rect().intersect(corte.0));
            egui::ScrollArea::vertical().id_salt("ao vivo").auto_shrink(false).stick_to_bottom(true).show(&mut u, |ui| {
                egui::Frame::new().inner_margin(14).show(ui, |ui| pecas::paragrafo_copiavel(ui, t, mono(12.), c.texto));
            });
        }
    }
}

/// Lê o JSON só quando o texto muda.
fn conferir_json(guardado: &mut (u64, Option<Erro>), t: &str) -> Option<Erro> {
    let mut h = DefaultHasher::new();
    t.hash(&mut h);
    let n = h.finish() | 1;
    if guardado.0 != n {
        *guardado = (n, if t.trim().is_empty() { None } else { Json::ler_com_variaveis(t).err() });
    }
    guardado.1.clone()
}

fn estado_do_json(ui: &mut Ui, id: Id, r: Rect, erro: &Option<Erro>, t: &str) {
    let c = cores();
    ui.painter().hline(r.x_range(), r.top(), Stroke::new(1., com_alfa(c.linha, 0.8)));
    let q = r.shrink2(vec2(14., 0.));
    match erro {
        Some(e) => {
            icones::pintar(ui.painter(), Rect::from_min_size(q.min, vec2(14., q.height())), Icone::Erro, 13., c.ruim.texto);
            let fim = escrever(ui.painter(), q.with_min_x(q.left() + 20.), &format!("Linha {}, coluna {}: {}", e.linha, e.coluna, e.motivo), normal(12.), c.ruim.texto);
            let resp = ui.interact(q.with_max_x(fim), id.with("erro"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() {
                por_cursor(ui.ctx(), id, t[..e.lugar.min(t.len())].chars().count());
            }
        }
        None if !t.trim().is_empty() => {
            escrever(ui.painter(), q, &format!("JSON certo, {}", tamanho(t.len() as u64)), normal(12.), c.apagado);
        }
        None => {}
    }
}

/// Uma chave de liga e desliga com título e explicação.
pub fn chave_com_texto(ui: &mut Ui, valor: &mut bool, titulo: &str, texto: &str) -> bool {
    let c = cores();
    let antes = *valor;
    ui.horizontal(|ui| {
        pecas::interruptor(ui, valor, titulo);
        ui.add_space(4.);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            pecas::linha(ui, titulo, media(13.5), c.texto);
            if !texto.is_empty() {
                pecas::paragrafo(ui, texto, normal(12.5), c.suave);
            }
        });
    });
    ui.add_space(4.);
    *valor != antes
}

/// Uma tecla que só vale quando nada está com o foco.
pub fn livre_para(ui: &Ui, k: Key) -> bool {
    ui.memory(|m| m.focused().is_none()) && ui.input(|i| i.key_pressed(k) && i.modifiers.is_none())
}

pub fn quantos_requests(n: usize) -> String {
    plural(n, "request", "requests")
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn a_barra_e_a_lista_andam_juntas() {
        let mut r = Request::novo("GET", "http://a/b?x=1&y=2");
        r.params = vec![];
        let mut e = Editor::novo("i", "n", r);
        assert_eq!((e.request.url.as_str(), e.request.params.len(), e.sujo), ("http://a/b", 2, false));
        e.request.params.insert(1, Linha::nova("fora", "9").desligada(true));
        e.url = "http://a/c?x=1&y=3&z={{t}}".into();
        e.url_mudou();
        let v: Vec<_> = e.request.params.iter().map(|l| (l.chave.as_str(), l.valor.as_str(), l.ligada)).collect();
        assert_eq!(v, [("x", "1", true), ("fora", "9", false), ("y", "3", true), ("z", "{{t}}", true)]);
        e.url = "http://a/c".into();
        e.url_mudou();
        assert_eq!(e.request.params.len(), 1);
        e.request.params.push(Linha::nova("k", "a b"));
        e.params_mudaram();
        assert_eq!(e.url, "http://a/c?k=a+b");
        e.conferir();
        assert!(e.sujo);
        e.descartar();
        assert!(!e.sujo && e.url == "http://a/b?x=1&y=2");
    }

    #[test]
    fn acompanha_o_arquivo_sem_perder_o_que_se_escreveu() {
        let mut e = Editor::novo("i", "n", Request::novo("GET", "http://a"));
        e.acompanhar("novo".into(), Request::novo("POST", "http://b"));
        assert_eq!((e.nome.as_str(), e.request.metodo.as_str(), e.sujo), ("novo", "POST", false));
        e.request.metodo = "PUT".into();
        e.conferir();
        e.acompanhar("novo".into(), Request::novo("DELETE", "http://c"));
        assert_eq!((e.request.metodo.as_str(), e.request.url.as_str(), e.sujo), ("PUT", "http://b", true));
    }
}
