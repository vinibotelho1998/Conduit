//! A resposta na tela: corpo em árvore, texto, imagem ou bytes, headers, cookies, conferências,
//! tempo de cada fase e o que foi enviado de verdade.
use super::{
    chegou::{Chegou, Falhou, TETO_DO_TEXTO, explicar_status, tempo},
    editor::{Fio, secoes},
    escrita::Folha,
    json::{self, Acao},
    tabela,
};
use crate::nucleo::{http::Tempos, modelo::Conta};
use base::{
    codigo::Linguagem,
    cor::{com_alfa, misturar},
    icones::{self, Icone},
    pecas::{self, Botao, Campo, Corte, Item, escrever, menu_do_botao, vazio},
    tema::{Tom, cores, forte, media, mono, mono_forte, normal, titulo},
    texto::{data_e_hora, plural, tamanho},
};
use egui::{Align, Id, Key, Layout, Rect, ScrollArea, Sense, Stroke, TextureHandle, TextureOptions, Ui, UiBuilder, pos2, vec2};
use std::{ops::Range, sync::Arc};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Secao {
    #[default]
    Corpo,
    Headers,
    Cookies,
    Testes,
    Tempo,
    Enviado,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Jeito {
    Arvore,
    #[default]
    Texto,
    Imagem,
    Bytes,
}

/// O que a resposta pede para quem a mostra.
#[derive(Clone, Debug, PartialEq)]
pub enum Feito {
    Copiar(String),
    Json(Acao),
    Salvar,
    Exemplo,
    Comparar,
    Cookies,
    Tentar,
    SemConferir,
    Depois,
    Rastro(String),
}

#[derive(Default)]
pub struct Quadro {
    pub chegou: Option<Arc<Chegou>>,
    pub secao: Secao,
    pub jeito: Jeito,
    arvore: json::Vista,
    textura: Option<TextureHandle>,
    pub busca: String,
    pub buscando: bool,
    focar: bool,
    procurado: Option<(String, Jeito)>,
    nos: Vec<usize>,
    trechos: Vec<Range<usize>>,
    atual: usize,
    ir: bool,
    problema: String,
    /// Onde começa cada linha, para textos grandes demais para um editor.
    linhas: Vec<Range<usize>>,
    /// O jeito que a pessoa escolheu para JSON fica para as próximas respostas.
    prefere_texto: bool,
}

pub fn tom_do_status(s: u16) -> Tom {
    let c = cores();
    match s {
        200..=299 => c.bom,
        300..=399 => c.info,
        400..=499 => c.aviso,
        500..=599 => c.ruim,
        _ => c.neutro,
    }
}

fn lingua(tipo: &str, texto: &str) -> Option<&'static Linguagem> {
    let t = texto.trim_start();
    let nome = if tipo.contains("json") || t.starts_with(['{', '[']) {
        "json"
    } else if tipo.contains("html") {
        "html"
    } else if tipo.contains("xml") || tipo.contains("svg") || t.starts_with("<?xml") {
        "xml"
    } else if tipo.contains("javascript") {
        "javascript"
    } else if tipo.contains("css") {
        "css"
    } else if tipo.contains("yaml") {
        "yaml"
    } else {
        return None;
    };
    Linguagem::do_nome(nome)
}

fn achar(texto: &str, q: &str) -> Vec<Range<usize>> {
    if q.is_empty() {
        return vec![];
    }
    let r = regex::RegexBuilder::new(&regex::escape(q)).case_insensitive(true).build();
    r.map(|r| r.find_iter(texto).take(5000).map(|m| m.range()).collect()).unwrap_or_default()
}

impl Quadro {
    pub fn trocar(&mut self, c: Arc<Chegou>) {
        self.textura = None;
        self.procurado = None;
        self.linhas.clear();
        self.arvore = c.json.as_ref().map(json::Vista::nova).unwrap_or_default();
        self.jeito = if c.imagem.is_some() {
            Jeito::Imagem
        } else if !c.e_texto {
            Jeito::Bytes
        } else if c.json.is_some() && !self.prefere_texto {
            Jeito::Arvore
        } else {
            Jeito::Texto
        };
        self.chegou = Some(c);
    }

    pub fn localizar(&mut self) {
        self.secao = Secao::Corpo;
        self.buscando = true;
        self.focar = true;
        if matches!(self.jeito, Jeito::Imagem | Jeito::Bytes) {
            self.buscando = false;
        }
    }

    pub fn proximo(&mut self, passo: i32) {
        let n = self.quantos() as i32;
        if n > 0 {
            self.atual = (self.atual as i32 + passo + n) as usize % n as usize;
            self.ir = true;
        }
    }

    fn quantos(&self) -> usize {
        if self.jeito == Jeito::Arvore { self.nos.len() } else { self.trechos.len() }
    }

    fn procurar(&mut self, c: &Chegou) {
        let chave = (if self.buscando { self.busca.clone() } else { String::new() }, self.jeito);
        if self.procurado.as_ref() == Some(&chave) {
            return;
        }
        self.problema.clear();
        self.nos.clear();
        self.trechos.clear();
        if !chave.0.trim().is_empty() {
            match (self.jeito, &c.json) {
                (Jeito::Arvore, Some(j)) => match json::procurar(j, chave.0.trim()) {
                    Ok(v) => self.nos = v,
                    Err(e) => self.problema = e,
                },
                _ => self.trechos = achar(c.para_ler(), &chave.0),
            }
        }
        self.atual = 0;
        self.ir = true;
        self.procurado = Some(chave);
    }

    /// Só o corpo da resposta, com a barra em cima. Devolve o que foi pedido.
    pub fn ver(&mut self, ui: &mut Ui, id: Id, onde: Rect, quebrar: &mut bool, edita: bool) -> Vec<Feito> {
        let mut feitos = Vec::new();
        let Some(c) = self.chegou.clone() else { return feitos };
        let k = cores();
        let mut corte = Corte(onde);
        self.barra(ui, corte.topo(46., 0.), &c, edita, &mut feitos);
        if let Some(f) = &c.falha {
            self.falhou(ui, corte.0, &c, f, edita, &mut feitos);
            return feitos;
        }
        let linha = corte.topo(34., 0.);
        let erradas = c.conferidas.iter().filter(|x| !x.certo).count();
        let certas = c.conferidas.len() - erradas;
        let testes = if erradas > 0 { format!("{erradas} de {}", c.conferidas.len()) } else { certas.to_string() };
        let mut lista = vec![Fio::novo(Secao::Corpo, "Corpo"), Fio::novo(Secao::Headers, "Headers").conta(c.headers.len())];
        if !c.cookies.is_empty() {
            lista.push(Fio::novo(Secao::Cookies, "Cookies").conta(c.cookies.len()));
        }
        if !c.conferidas.is_empty() {
            lista.push(Fio::novo(Secao::Testes, "Testes").texto(testes, if erradas > 0 { k.ruim } else { k.bom }));
        }
        lista.extend([Fio::novo(Secao::Tempo, "Tempo"), Fio::novo(Secao::Enviado, "Enviado")]);
        if !lista.iter().any(|f| f.valor == self.secao) {
            self.secao = Secao::Corpo;
        }
        secoes(ui, id.with("secoes"), linha, &mut self.secao, &lista);
        if let Some(a) = &c.aviso {
            let r = corte.topo(52., 0.).shrink2(vec2(10., 7.));
            pecas::dentro(ui, r, |ui| pecas::faixa(ui, k.aviso, Icone::Alerta, a, |_| {}));
        }
        let resto = corte.0;
        match self.secao {
            Secao::Corpo => self.corpo(ui, id, resto, &c, quebrar, edita, &mut feitos),
            Secao::Headers => {
                let mut copiou = None;
                tabela::mostrar(ui, id.with("headers"), resto, &c.headers, &mut copiou);
                feitos.extend(copiou.map(Feito::Copiar));
            }
            Secao::Cookies => {
                let base = corte.base(40., 0.);
                let mut copiou = None;
                tabela::mostrar(ui, id.with("cookies"), corte.0, &c.cookies, &mut copiou);
                feitos.extend(copiou.map(Feito::Copiar));
                pecas::em_fila(ui, base.shrink2(vec2(12., 4.)), |ui| {
                    if edita && Botao::novo("Ver todos os cookies guardados").leve().pequeno().icone(Icone::Cereja).ver(ui).clicked() {
                        feitos.push(Feito::Cookies);
                    }
                });
            }
            Secao::Testes => self.testes(ui, id, resto, &c, edita, &mut feitos),
            Secao::Tempo => Self::tempo(ui, id, resto, &c),
            Secao::Enviado => Self::enviado(ui, id, resto, &c, &mut feitos),
        }
        feitos
    }

    fn barra(&mut self, ui: &mut Ui, onde: Rect, c: &Chegou, edita: bool, feitos: &mut Vec<Feito>) {
        let k = cores();
        let r = onde.shrink2(vec2(12., 7.));
        let mut x = r.left();
        if let Some(f) = &c.falha {
            let tom = if f.parado { k.neutro } else { k.ruim };
            x = pecas::pintar_etiqueta(ui.painter(), pos2(x, r.center().y), Some(if f.parado { Icone::Parar } else { Icone::Erro }), if f.parado { "Cancelado" } else { "Sem resposta" }, tom, 200.).right();
        } else {
            let tom = tom_do_status(c.status);
            let motivo = c.motivo_ou_nome().to_owned();
            let g = ui.painter().layout_no_wrap(c.status.to_string(), forte(14.), tom.texto);
            let m = pecas::cortado(ui.painter(), &motivo, media(13.), tom.texto, 170.);
            let caixa = Rect::from_min_size(pos2(x, r.center().y - 14.), vec2(g.size().x + if motivo.is_empty() { 0. } else { m.size().x + 7. } + 22., 28.));
            ui.painter().rect_filled(caixa, 9, tom.fundo);
            ui.painter().galley(pos2(caixa.left() + 11., caixa.center().y - g.size().y / 2.), g.clone(), tom.texto);
            ui.painter().galley(pos2(caixa.left() + 18. + g.size().x, caixa.center().y - m.size().y / 2.), m, tom.texto);
            let resp = ui.interact(caixa, ui.scope_id().with("status"), Sense::hover());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Label, true, format!("Status {} {motivo}", c.status)));
            pecas::dica(resp, explicar_status(c.status), None);
            x = caixa.right();
        }
        let t = if c.falha.is_some() { tempo(c.ms) } else { format!("{}   {}", tempo(c.ms), tamanho(c.bytes)) };
        let fim = escrever(ui.painter(), Rect::from_min_max(pos2(x + 12., r.top()), pos2(r.right() - 120., r.bottom())), &t, normal(13.), k.suave);
        if c.trafegado > 0 && c.trafegado < c.bytes {
            let area = Rect::from_min_max(pos2(x + 12., r.top()), pos2(fim, r.bottom()));
            pecas::dica(ui.interact(area, ui.scope_id().with("tamanho"), Sense::hover()), &format!("{} pela rede, comprimido", tamanho(c.trafegado)), None);
        }
        pecas::do_fim(ui, r, |ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            let b = Botao::so_icone(Icone::OpcoesEmPe, "Mais ações da resposta").leve().altura(28.).ver(ui);
            menu_do_botao(&b, 270., |m| {
                let sem = c.falha.is_some().then_some("Não houve resposta");
                if m.com(Item::novo(Icone::Baixar, "Salvar o corpo num arquivo").desligado_se(sem)) {
                    feitos.push(Feito::Salvar);
                }
                if edita && m.com(Item::novo(Icone::Alfinete, "Guardar como exemplo no request").desligado_se(sem)) {
                    feitos.push(Feito::Exemplo);
                }
                if m.com(Item::novo(Icone::Trocar, "Comparar com outra resposta").desligado_se(sem)) {
                    feitos.push(Feito::Comparar);
                }
                if let Some((n, v)) = rastro(&c.headers).or_else(|| rastro(&c.enviados)) {
                    m.separar();
                    if m.com(Item::novo(Icone::Etiqueta, "Copiar o id de rastreio").detalhe(n)) {
                        feitos.push(Feito::Rastro(v));
                    }
                }
                m.separar();
                if m.item(Icone::Copiar, "Copiar status, headers e corpo") {
                    let h: String = c.headers.iter().map(|(k, v)| format!("{k}: {v}\n")).collect();
                    feitos.push(Feito::Copiar(format!("{} {}\n{h}\n{}", c.status, c.motivo_ou_nome(), c.para_ler())));
                }
            });
            if c.e_texto && !c.texto.is_empty() && Botao::so_icone(Icone::Copiar, "Copiar o corpo").leve().altura(28.).ver(ui).clicked() {
                feitos.push(Feito::Copiar(c.para_ler().to_owned()));
            }
            if c.e_texto && c.falha.is_none() && Botao::so_icone(Icone::Busca, "Procurar na resposta").leve().altura(28.).ativo(self.buscando).atalho("Ctrl+F").ver(ui).clicked() {
                if self.buscando { self.buscando = false } else { self.localizar() }
            }
        });
        ui.painter().hline(onde.shrink2(vec2(0., 0.)).x_range(), onde.bottom(), Stroke::new(1., com_alfa(k.linha, 0.)));
    }

    fn falhou(&self, ui: &mut Ui, onde: Rect, c: &Chegou, f: &Falhou, edita: bool, feitos: &mut Vec<Feito>) {
        let certificado = f.motivo.to_lowercase().contains("certificado") || f.detalhe.to_lowercase().contains("certificado");
        pecas::dentro(ui, onde, |ui| {
            let texto = if f.parado || f.detalhe.is_empty() || f.detalhe == f.motivo { String::new() } else { f.detalhe.clone() };
            vazio(ui, if f.parado { Icone::Parar } else { Icone::NuvemFora }, &f.motivo, &texto, |ui| {
                if edita {
                    ui.horizontal(|ui| {
                        // Centraliza os botões na mão, porque a fileira não sabe a largura antes.
                        let largura = if certificado { 330. } else { 140. };
                        ui.add_space(((ui.available_width() - largura) / 2.).max(0.));
                        if Botao::novo("Tentar de novo").icone(Icone::Atualizar).ver(ui).clicked() {
                            feitos.push(Feito::Tentar);
                        }
                        if certificado && Botao::novo("Enviar sem conferir").leve().dica("Desliga a conferência do certificado só neste request").ver(ui).clicked() {
                            feitos.push(Feito::SemConferir);
                        }
                    });
                }
                if !c.url.is_empty() {
                    ui.add_space(10.);
                    pecas::paragrafo_copiavel(ui, format!("{} {}", c.metodo, c.url), mono(12.), cores().apagado);
                }
            });
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn corpo(&mut self, ui: &mut Ui, id: Id, onde: Rect, c: &Chegou, quebrar: &mut bool, edita: bool, feitos: &mut Vec<Feito>) {
        let k = cores();
        if c.bytes == 0 && c.corpo.is_empty() && c.texto.is_empty() {
            pecas::dentro(ui, onde, |ui| vazio(ui, Icone::Nuvem, "A resposta veio sem corpo", explicar_status(c.status), |_| {}));
            return;
        }
        self.procurar(c);
        let mut corte = Corte(onde);
        let ferramentas = corte.topo(34., 0.).shrink2(vec2(10., 3.));
        let mut jeitos: Vec<(Jeito, &str)> = vec![];
        if c.json.is_some() {
            jeitos.push((Jeito::Arvore, "Árvore"));
        }
        if c.imagem.is_some() {
            jeitos.push((Jeito::Imagem, "Imagem"));
        }
        if c.e_texto {
            jeitos.push((Jeito::Texto, "Texto"));
        }
        jeitos.push((Jeito::Bytes, "Bytes"));
        pecas::em_fila(ui, ferramentas, |ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            for (j, nome) in jeitos {
                if Botao::novo(nome).leve().pequeno().ativo(self.jeito == j).ver(ui).clicked() {
                    self.jeito = j;
                    if c.json.is_some() {
                        self.prefere_texto = j != Jeito::Arvore;
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.;
                if self.jeito == Jeito::Texto && Botao::so_icone(Icone::Linhas, "Quebrar linhas compridas").leve().pequeno().ativo(*quebrar).ver(ui).clicked() {
                    *quebrar = !*quebrar;
                }
                if let (Jeito::Arvore, Some(j)) = (self.jeito, &c.json) {
                    if Botao::so_icone(Icone::Juntar, "Recolher tudo").leve().pequeno().ver(ui).clicked() {
                        self.arvore.tudo(j, false);
                    }
                    if Botao::so_icone(Icone::Setas, "Abrir tudo").leve().pequeno().ver(ui).clicked() {
                        self.arvore.tudo(j, true);
                    }
                }
                let tipo = c.tipo.split(';').next().unwrap_or_default().to_owned();
                let livre = ui.available_rect_before_wrap();
                if livre.width() > 90. {
                    pecas::escrever_fim(ui.painter(), livre.shrink2(vec2(6., 0.)), &tipo, normal(12.), k.apagado);
                }
            });
        });
        if self.buscando && matches!(self.jeito, Jeito::Arvore | Jeito::Texto) {
            self.ver_busca(ui, id, corte.topo(40., 0.).shrink2(vec2(10., 3.)));
        }
        if c.cortado {
            escrever(ui.painter(), corte.topo(22., 0.).shrink2(vec2(14., 0.)), "O histórico guarda só o começo deste corpo.", normal(12.), k.aviso.texto);
        }
        ui.painter().hline(corte.0.x_range(), corte.0.top(), Stroke::new(1., com_alfa(k.linha, 0.8)));
        match self.jeito {
            Jeito::Arvore => {
                let Some(j) = &c.json else { return };
                let trilha = self.arvore.escolhido.map(|_| corte.base(28., 0.));
                if self.ir {
                    self.ir = false;
                    if let Some(n) = self.nos.get(self.atual) {
                        self.arvore.mostrar(j, *n);
                    }
                }
                let a = self.arvore.ver(ui, id.with("arvore"), corte.0.with_min_y(corte.0.top() + 4.), j, &self.nos, edita);
                feitos.extend(a.map(Feito::Json));
                if let Some(r) = trilha {
                    ui.painter().hline(r.x_range(), r.top(), Stroke::new(1., com_alfa(k.linha, 0.8)));
                    self.arvore.trilha(ui, r.shrink2(vec2(14., 2.)), j);
                }
            }
            Jeito::Texto => {
                let t = c.para_ler();
                if t.len() > TETO_DO_TEXTO {
                    self.texto_grande(ui, id, corte.0, t, feitos);
                } else {
                    let f = Folha { lingua: lingua(&c.tipo, t), quebrar: *quebrar, nome: "Corpo da resposta", achados: &self.trechos, atual: Some(self.atual), ir: std::mem::take(&mut self.ir), ..Default::default() };
                    f.ler(ui, id.with("texto"), corte.0, t);
                }
            }
            Jeito::Imagem => {
                let Some(i) = &c.imagem else { return };
                let t = self.textura.get_or_insert_with(|| ui.ctx().load_texture("resposta", i.clone(), TextureOptions::LINEAR));
                let r = corte.0.shrink(14.);
                let s = t.resolution_vec2();
                let e = (r.width() / s.x).min((r.height() - 24.) / s.y).min(1.);
                let onde = Rect::from_center_size(pos2(r.center().x, r.top() + (r.height() - 24.) / 2.), s * e);
                ui.painter().rect_filled(onde.expand(1.), 4, k.realce);
                ui.painter().image(t.id(), onde, Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)), egui::Color32::WHITE);
                ui.painter().text(pos2(r.center().x, r.bottom()), egui::Align2::CENTER_BOTTOM, format!("{} x {}", s.x, s.y), normal(12.), k.apagado);
            }
            Jeito::Bytes => bytes(ui, id, corte.0, &c.corpo),
        }
    }

    fn ver_busca(&mut self, ui: &mut Ui, id: Id, onde: Rect) {
        let k = cores();
        pecas::do_fim(ui, onde, |ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            if Botao::so_icone(Icone::Fechar, "Fechar a busca").leve().altura(28.).ver(ui).clicked() {
                self.buscando = false;
            }
            if Botao::so_icone(Icone::SetaBaixo, "Próximo").leve().altura(28.).atalho("F3").ver(ui).clicked() {
                self.proximo(1);
            }
            if Botao::so_icone(Icone::SetaCima, "Anterior").leve().altura(28.).ver(ui).clicked() {
                self.proximo(-1);
            }
            let n = self.quantos();
            let t = if !self.problema.is_empty() { "caminho incompleto".to_owned() } else if self.busca.is_empty() { String::new() } else if n == 0 { "nada".into() } else { format!("{} de {n}", self.atual + 1) };
            ui.label(egui::RichText::new(t).font(normal(12.)).color(k.suave));
            let campo = id.with("busca");
            let largura = ui.available_width();
            let dica = if self.jeito == Jeito::Arvore { "Procurar, ou um caminho como $.itens[0].id" } else { "Procurar" };
            let r = Campo::busca(&mut self.busca, dica).esc_fecha().altura(30.).largura(largura).id(campo).ver(ui);
            if std::mem::take(&mut self.focar) {
                r.request_focus();
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                self.proximo(if ui.input(|i| i.modifiers.shift) { -1 } else { 1 });
                r.request_focus();
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                self.buscando = false;
            }
        });
    }

    /// Texto grande vai por linhas, sem montar tudo de uma vez. Cada linha se copia pelo menu.
    fn texto_grande(&mut self, ui: &mut Ui, id: Id, onde: Rect, t: &str, feitos: &mut Vec<Feito>) {
        if self.linhas.is_empty() {
            let mut i = 0;
            for l in t.split_inclusive('\n') {
                self.linhas.push(i..i + l.trim_end_matches(['\n', '\r']).len());
                i += l.len();
            }
        }
        let k = cores();
        let alvo = std::mem::take(&mut self.ir).then(|| self.trechos.get(self.atual)).flatten().map(|r| self.linhas.partition_point(|l| l.start <= r.start).saturating_sub(1));
        let (linhas, trechos, atual) = (&self.linhas, &self.trechos, self.atual);
        let mut u = ui.new_child(UiBuilder::new().max_rect(onde).layout(Layout::top_down(Align::Min)));
        u.set_clip_rect(ui.clip_rect().intersect(onde));
        let margem = (linhas.len().max(100).ilog10() + 1) as f32 * 7. + 22.;
        let algarismo = ui.fonts_mut(|f| f.glyph_width(&mono(12.5), '0'));
        let json = lingua("", t);
        pecas::linhas(&mut u, id.with("grande"), 17., linhas.len(), alvo, |ui, i, r| {
            let l = &linhas[i];
            let mut fim = l.end.min(l.start + 4000);
            while !t.is_char_boundary(fim) {
                fim -= 1;
            }
            let trecho = &t[l.start..fim];
            let p = ui.painter();
            for (n, a) in trechos.iter().enumerate().skip(trechos.partition_point(|a| a.end <= l.start)).take_while(|(_, a)| a.start < fim) {
                let x = |b: usize| r.left() + margem + trecho[..b.saturating_sub(l.start).min(trecho.len())].chars().count() as f32 * algarismo;
                p.rect_filled(Rect::from_min_max(pos2(x(a.start), r.top()), pos2(x(a.end.min(fim)), r.bottom())), 3, com_alfa(k.aviso.cor, if n == atual { 0.55 } else { 0.25 }));
            }
            p.text(pos2(r.left() + margem - 12., r.center().y), egui::Align2::RIGHT_CENTER, i + 1, mono(11.), com_alfa(k.apagado, 0.7));
            let mut job = egui::text::LayoutJob::default();
            let mut estado = base::codigo::Estado::default();
            match json {
                Some(g) => g.pintar(trecho, &mut estado).into_iter().for_each(|(q, c)| job.append(&trecho[q], 0., egui::TextFormat::simple(mono(12.5), if c == base::codigo::Classe::Normal { k.texto } else { c.cor() }))),
                None => job.append(trecho, 0., egui::TextFormat::simple(mono(12.5), k.texto)),
            }
            job.wrap.max_width = f32::INFINITY;
            let g = ui.fonts_mut(|f| f.layout_job(job));
            p.galley(pos2(r.left() + margem, r.center().y - g.size().y / 2.), g, k.texto);
            let resp = ui.interact(r, id.with(("linha", i)), Sense::click());
            pecas::menu_de_contexto(&resp, |m| {
                if m.item(Icone::Copiar, "Copiar esta linha") {
                    feitos.push(Feito::Copiar(t[l.clone()].to_owned()));
                }
            });
        });
    }

    fn testes(&self, ui: &mut Ui, id: Id, onde: Rect, c: &Chegou, edita: bool, feitos: &mut Vec<Feito>) {
        let k = cores();
        let mut corte = Corte(onde);
        if edita {
            let r = corte.base(40., 0.).shrink2(vec2(12., 5.));
            pecas::em_fila(ui, r, |ui| {
                if Botao::novo("Editar o que conferir").leve().pequeno().icone(Icone::Editar).ver(ui).clicked() {
                    feitos.push(Feito::Depois);
                }
            });
        }
        let mut u = ui.new_child(UiBuilder::new().max_rect(corte.0).layout(Layout::top_down(Align::Min)));
        pecas::linhas(&mut u, id.with("testes"), 46., c.conferidas.len(), None, |ui, i, r| {
            let x = &c.conferidas[i];
            let guardar = x.regra.conta == Conta::Guardar;
            let tom = if x.certo { k.bom } else { k.ruim };
            icones::pintar(ui.painter(), Rect::from_min_size(r.min + vec2(12., 0.), vec2(20., r.height())), if x.certo { Icone::CertoRedondo } else { Icone::Erro }, 17., tom.texto);
            let nome = if guardar { format!("{} em {{{{{}}}}}", x.regra.onde, x.regra.alvo) } else { format!("{} {} {}", x.regra.onde, x.regra.conta.nome(), if x.regra.conta == Conta::Existe { "" } else { &x.regra.alvo }) };
            let texto = Rect::from_min_max(pos2(r.left() + 42., r.top() + 6.), pos2(r.right() - 12., r.top() + 24.));
            escrever(ui.painter(), texto, nome.trim(), media(13.), k.texto);
            escrever(ui.painter(), texto.translate(vec2(0., 17.)), &if guardar && x.certo { "guardado".to_owned() } else { x.motivo.clone() }, normal(12.), if x.certo { k.suave } else { k.ruim.texto });
            ui.painter().hline(r.shrink2(vec2(12., 0.)).x_range(), r.bottom() - 0.5, Stroke::new(1., com_alfa(k.linha, 0.5)));
        });
    }

    fn tempo(ui: &mut Ui, id: Id, onde: Rect, c: &Chegou) {
        let k = cores();
        rolar(ui, id.with("tempo"), onde, |ui| {
            if c.passos.is_empty() {
                pecas::paragrafo(ui, "Este envio foi guardado sem o tempo de cada fase.", normal(13.), k.suave);
            }
            let varios = c.passos.len() > 1;
            for (i, p) in c.passos.iter().enumerate() {
                if varios {
                    ui.add_space(if i > 0 { 16. } else { 0. });
                    pecas::paragrafo(ui, format!("{}  {} {}", p.status, p.metodo, p.url), mono(12.), k.texto);
                }
                let t = &p.tempos;
                if *t != Tempos::default() {
                    barras(ui, t);
                }
                let mut fatos: Vec<(String, String)> = Vec::new();
                if !p.ip.is_empty() {
                    fatos.push(("Endereço".into(), p.ip.clone()));
                }
                if let Some(x) = &p.proxy {
                    fatos.push(("Proxy".into(), x.clone()));
                }
                fatos.extend(c.certificados.get(i).into_iter().flatten().cloned());
                ui.add_space(8.);
                for (nome, valor) in fatos {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(130., 22.), Sense::hover());
                        escrever(ui.painter(), r, &nome, normal(12.5), k.suave);
                        pecas::paragrafo_copiavel(ui, valor, mono(12.), k.texto);
                    });
                }
            }
            if !c.auth.is_empty() {
                ui.add_space(10.);
                pecas::paragrafo(ui, format!("Autenticação: {}", c.auth), normal(12.5), k.suave);
            }
            if c.quando > 0 {
                ui.add_space(4.);
                pecas::paragrafo(ui, format!("Enviado em {}", data_e_hora(c.quando)), normal(12.5), k.apagado);
            }
        });
    }

    fn enviado(ui: &mut Ui, id: Id, onde: Rect, c: &Chegou, feitos: &mut Vec<Feito>) {
        let k = cores();
        let limpo = |t: &str| crate::nucleo::variaveis::esconder(t, &c.segredos);
        rolar(ui, id.with("enviado"), onde, |ui| {
            ui.horizontal(|ui| {
                pecas::linha(ui, "O pedido como saiu daqui", titulo(14.), k.texto);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if Botao::so_icone(Icone::Copiar, "Copiar o pedido").leve().altura(28.).ver(ui).clicked() {
                        let h: String = c.enviados.iter().map(|(k, v)| format!("{k}: {}\n", limpo(v))).collect();
                        feitos.push(Feito::Copiar(format!("{} {}\n{h}\n{}", c.metodo, limpo(&c.url), limpo(&c.pedido))));
                    }
                });
            });
            ui.add_space(4.);
            pecas::paragrafo_copiavel(ui, format!("{} {}", c.metodo, limpo(&c.url)), mono_forte(12.), k.texto);
            ui.add_space(6.);
            ui.spacing_mut().interact_size.y = 18.;
            for (n, v) in &c.enviados {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.;
                    ui.label(egui::RichText::new(format!("{n}:")).font(mono(12.)).color(k.suave));
                    ui.label(egui::RichText::new(limpo(v)).font(mono(12.)).color(k.texto));
                });
            }
            if !c.pedido.is_empty() {
                ui.add_space(10.);
                let t = limpo(&c.pedido);
                let corte: String = t.chars().take(20_000).collect();
                pecas::paragrafo_copiavel(ui, corte, mono(12.), k.texto);
            }
        });
    }
}

pub fn rolar(ui: &mut Ui, id: Id, onde: Rect, f: impl FnOnce(&mut Ui)) {
    let mut u = ui.new_child(UiBuilder::new().max_rect(onde).layout(Layout::top_down(Align::Min)));
    u.set_clip_rect(ui.clip_rect().intersect(onde));
    ScrollArea::vertical().id_salt(id).auto_shrink(false).max_height(onde.height()).min_scrolled_height(onde.height()).show(&mut u, |ui| {
        egui::Frame::new().inner_margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 3.;
            f(ui);
        });
    });
}

/// Cada fase começa onde a anterior terminou, para ver de onde vem a demora.
fn barras(ui: &mut Ui, t: &Tempos) {
    let k = cores();
    let fases = [("Endereço", t.endereco), ("Conexão", t.conexao), ("Segurança", t.tls), ("Envio", t.envio), ("Espera", t.espera), ("Recebimento", t.resposta)];
    let soma: f64 = fases.iter().map(|f| f.1).sum::<f64>().max(0.001);
    let maior = fases.iter().map(|f| f.1).fold(0., f64::max);
    let mut de = 0.;
    for (nome, v) in fases {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.), Sense::hover());
        escrever(ui.painter(), r.with_max_x(r.left() + 100.), nome, normal(12.5), if v > 0. { k.suave } else { k.apagado });
        let trilho = Rect::from_min_max(pos2(r.left() + 110., r.center().y - 4.), pos2(r.right() - 112., r.center().y + 4.));
        ui.painter().rect_filled(trilho, 4, com_alfa(k.linha, 0.5));
        if v > 0. {
            let x = |a: f64| trilho.left() + trilho.width() * (a / soma) as f32;
            let b = Rect::from_min_max(pos2(x(de), trilho.top()), pos2(x(de + v).max(x(de) + 3.), trilho.bottom()));
            // A fase que mais demorou fica na cor cheia.
            ui.painter().rect_filled(b, 4, if v == maior { k.destaque } else { misturar(k.painel, k.destaque, 0.5) });
        }
        pecas::escrever_fim(ui.painter(), r, &if v > 0. { tempo(v) } else { String::new() }, mono(12.), k.texto);
        de += v;
    }
}

fn bytes(ui: &mut Ui, id: Id, onde: Rect, b: &[u8]) {
    let k = cores();
    let mut u = ui.new_child(UiBuilder::new().max_rect(onde).layout(Layout::top_down(Align::Min)));
    u.set_clip_rect(ui.clip_rect().intersect(onde));
    let letra = ui.fonts_mut(|f| f.glyph_width(&mono(12.), '0'));
    // Quantos por linha cabem, de oito em oito.
    let por = (((onde.width() - 110.) / (letra * 4.1)) as usize / 8 * 8).clamp(8, 32);
    pecas::linhas(&mut u, id.with("bytes"), 18., b.len().div_ceil(por), None, |ui, i, r| {
        let l = &b[i * por..((i + 1) * por).min(b.len())];
        let hex: String = l.iter().enumerate().map(|(n, x)| format!("{x:02x}{}", if n % 8 == 7 { "  " } else { " " })).collect();
        let ascii: String = l.iter().map(|x| if (32..127).contains(x) { *x as char } else { '·' }).collect();
        let y = r.center().y;
        let p = ui.painter();
        p.text(pos2(r.left() + 14., y), egui::Align2::LEFT_CENTER, format!("{:08x}", i * por), mono(12.), k.apagado);
        p.text(pos2(r.left() + 90., y), egui::Align2::LEFT_CENTER, hex, mono(12.), k.texto);
        p.text(pos2(r.left() + 90. + letra * (por as f32 * 3. + por as f32 / 8. + 1.), y), egui::Align2::LEFT_CENTER, ascii, mono(12.), k.marca.texto);
    });
}

/// O header que liga este envio aos registros do servidor.
fn rastro(h: &[(String, String)]) -> Option<(String, String)> {
    ["x-request-id", "x-correlation-id", "traceparent", "x-amzn-trace-id", "x-amzn-requestid", "cf-ray", "x-trace-id", "request-id"].iter().find_map(|n| h.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)).cloned())
}

/// Uma linha curta sobre as conferências, para mostrar em listas.
pub fn placar(c: &Chegou) -> Option<(String, bool)> {
    let erradas = c.conferidas.iter().filter(|x| !x.certo).count();
    (!c.conferidas.is_empty()).then(|| (if erradas == 0 { plural(c.conferidas.len(), "teste certo", "testes certos") } else { format!("{erradas} de {} errados", c.conferidas.len()) }, erradas == 0))
}
