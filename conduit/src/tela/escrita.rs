//! Onde se escreve com variáveis: o campo de uma linha e o editor de várias. Os dois pintam cada
//! `{{nome}}`, mostram de onde vem o valor e completam o nome enquanto se digita.
use crate::nucleo::variaveis::{DINAMICAS, MARCA, Variaveis};
use base::{
    codigo::{Classe, Estado, Linguagem},
    cor::{com_alfa, misturar},
    tema::{RAIO_ITEM, Tom, cores, media, mono, normal},
};
use egui::{
    Align, Align2, Area, Color32, CornerRadius, CursorIcon, FontId, Frame, Galley, Id, Key, Layout, Modifiers, Order, Pos2, Rect, Response, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, UiBuilder, Vec2, pos2,
    text::{CCursor, CCursorRange, LayoutJob, TextFormat},
    text_edit::TextEditState,
    vec2,
};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
    sync::{Arc, Mutex},
};

/// O que as variáveis valem no lugar onde se está escrevendo.
#[derive(Clone, Default)]
pub struct Sabe(pub Arc<Variaveis>);

impl Sabe {
    pub fn dinamica(nome: &str) -> Option<&'static str> {
        DINAMICAS.iter().find(|(n, _)| *n == nome).map(|(_, d)| *d)
    }
    pub fn conhece(&self, nome: &str) -> bool {
        self.0.contains_key(nome) || Self::dinamica(nome).is_some()
    }
    fn tom(&self, nome: &str) -> Tom {
        if self.conhece(nome) { cores().marca } else { cores().ruim }
    }
    /// Os nomes que combinam com o começo, os que começam igual primeiro.
    fn parecidos(&self, comeco: &str) -> Vec<(String, String)> {
        let p = comeco.to_lowercase();
        let mut v: Vec<(bool, String, String)> = self.0.iter().map(|(k, v)| (k.clone(), v.mostrada())).chain(DINAMICAS.iter().map(|(k, d)| ((*k).to_owned(), (*d).to_owned()))).filter(|(k, _)| k.to_lowercase().contains(&p)).map(|(k, d)| (!k.to_lowercase().starts_with(&p), k, d)).collect();
        v.sort_by(|a, b| (a.0, a.1.starts_with('$'), &a.1).cmp(&(b.0, b.1.starts_with('$'), &b.1)));
        v.into_iter().map(|(_, k, d)| (k, d)).collect()
    }
}

fn formato(fonte: &FontId, cor: Color32) -> TextFormat {
    TextFormat { font_id: fonte.clone(), color: cor, valign: Align::Center, ..Default::default() }
}

/// Põe um pedaço de texto, com as variáveis marcadas.
fn por_trecho(job: &mut LayoutJob, t: &str, fonte: &FontId, cor: Color32, sabe: &Sabe) {
    let mut fim = 0;
    for m in MARCA.captures_iter(t) {
        let (tudo, nome) = (m.get(0).unwrap(), &m[1]);
        job.append(&t[fim..tudo.start()], 0., formato(fonte, cor));
        let tom = sabe.tom(nome);
        job.append(tudo.as_str(), 0., TextFormat { background: tom.fundo, expand_bg: 1., ..formato(fonte, tom.texto) });
        fim = tudo.end();
    }
    job.append(&t[fim..], 0., formato(fonte, cor));
}

/// A variável que está sob este caractere.
fn variavel_em(t: &str, letra: usize) -> Option<String> {
    let byte = t.char_indices().nth(letra).map_or(t.len(), |(b, _)| b);
    MARCA.captures_iter(t).find(|m| m.get(0).unwrap().range().contains(&byte)).map(|m| m[1].to_owned())
}

/// Nome, valor e de onde veio.
pub fn explicar(ui: &mut Ui, sabe: &Sabe, nome: &str) {
    let c = cores();
    ui.set_max_width(380.);
    ui.spacing_mut().item_spacing.y = 3.;
    ui.label(RichText::new(nome).font(base::tema::mono_forte(12.5)).color(c.texto));
    let Some(v) = sabe.0.get(nome) else {
        let t = Sabe::dinamica(nome).map_or_else(|| "Esta variável não tem valor aqui.".to_owned(), |d| format!("Nasce no envio: {d}"));
        ui.label(RichText::new(t).font(normal(12.5)).color(if sabe.conhece(nome) { c.suave } else { c.ruim.texto }));
        return;
    };
    let mut valor: String = v.mostrada().chars().take(300).collect();
    if valor.is_empty() {
        valor = if v.secreta { "secreta, ainda sem valor".into() } else { "vazia".into() };
    }
    ui.label(RichText::new(valor).font(mono(12.)).color(c.marca.texto));
    let de = if v.escopo.nome() == v.origem.to_lowercase() || v.dono.is_empty() { format!("Vem de {}", v.origem.to_lowercase()) } else { format!("Vem de {}, {}", v.origem, v.escopo.nome()) };
    ui.label(RichText::new(de).font(normal(12.)).color(c.suave));
    for (escopo, origem, valor) in &v.perdidas {
        ui.label(RichText::new(format!("Encobre {origem}, {}: {}", escopo.nome(), valor.chars().take(60).collect::<String>())).font(normal(12.)).color(c.apagado));
    }
}

// ---- completar ----

#[derive(Clone, Default)]
struct Completar {
    aberto: bool,
    escolha: usize,
    /// Do começo do que será trocado até o cursor, em letras.
    trecho: Range<usize>,
    /// O que entra no texto, e a explicação ao lado.
    opcoes: Vec<(String, String)>,
    variavel: bool,
}

fn fatia(t: &str, r: Range<usize>) -> Range<usize> {
    let onde = |n: usize| t.char_indices().nth(n).map_or(t.len(), |(b, _)| b);
    onde(r.start)..onde(r.end)
}

/// O que dá para completar com o cursor neste ponto.
fn procurar(t: &str, cursor: usize, sabe: &Sabe, sugestoes: &[&str]) -> Option<Completar> {
    let antes = &t[fatia(t, 0..cursor)];
    let linha = antes.rsplit('\n').next().unwrap_or_default();
    if let Some(i) = linha.rfind("{{") {
        let comeco = &linha[i + 2..];
        if !comeco.contains('}') && comeco.chars().all(|c| c.is_alphanumeric() || "_.-$ ".contains(c)) {
            let opcoes = sabe.parecidos(comeco.trim());
            let n = comeco.chars().count();
            return (!opcoes.is_empty()).then_some(Completar { aberto: true, escolha: 0, trecho: cursor - n - 2..cursor, opcoes, variavel: true });
        }
    }
    if sugestoes.is_empty() || antes.is_empty() || antes.len() != t.len() {
        return None;
    }
    let p = antes.to_lowercase();
    let mut opcoes: Vec<(String, String)> = sugestoes.iter().filter(|s| s.to_lowercase().starts_with(&p)).chain(sugestoes.iter().filter(|s| !s.to_lowercase().starts_with(&p) && s.to_lowercase().contains(&p))).map(|s| ((*s).to_owned(), String::new())).collect();
    opcoes.retain(|(o, _)| *o != antes);
    (!opcoes.is_empty()).then_some(Completar { aberto: true, escolha: 0, trecho: 0..cursor, opcoes, variavel: false })
}

fn aceitar(ctx: &egui::Context, id: Id, texto: &mut String, c: &Completar, i: usize) {
    let Some((nome, _)) = c.opcoes.get(i) else { return };
    let r = fatia(texto, c.trecho.clone());
    let resto = &texto[r.end..];
    let novo = if c.variavel { format!("{{{{{nome}}}}}") } else { nome.clone() };
    // Quem já tinha as chaves de fechar não ganha outras.
    let fim = if c.variavel && resto.trim_start_matches(' ').starts_with("}}") { r.end + resto.find("}}").unwrap() + 2 } else { r.end };
    texto.replace_range(r.start..fim, &novo);
    por_cursor(ctx, id, c.trecho.start + novo.chars().count());
}

pub fn por_cursor(ctx: &egui::Context, id: Id, letra: usize) {
    let mut e = TextEditState::load(ctx, id).unwrap_or_default();
    e.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(letra))));
    e.store(ctx, id);
    ctx.memory_mut(|m| m.request_focus(id));
}

/// As teclas que são da lista, antes de o campo ver. Devolve se o texto mudou.
fn teclas_da_lista(ui: &Ui, id: Id, texto: &mut String, c: &mut Completar) -> bool {
    if !c.aberto {
        return false;
    }
    let (cima, baixo, sim, nao) = ui.input_mut(|i| {
        let mut k = |k| i.consume_key(Modifiers::NONE, k);
        (k(Key::ArrowUp), k(Key::ArrowDown), k(Key::Enter) | k(Key::Tab), k(Key::Escape))
    });
    let n = c.opcoes.len().max(1);
    if cima {
        c.escolha = (c.escolha + n - 1) % n;
    }
    if baixo {
        c.escolha = (c.escolha + 1) % n;
    }
    if nao {
        c.aberto = false;
        ui.memory_mut(|m| m.request_focus(id));
    }
    if sim {
        aceitar(ui.ctx(), id, texto, c, c.escolha);
        c.aberto = false;
    }
    sim
}

/// A lista embaixo do cursor. Devolve o que foi clicado.
fn ver_lista(ui: &Ui, id: Id, c: &mut Completar, cursor: Rect) -> Option<usize> {
    const VISIVEIS: usize = 8;
    const ALTO: f32 = 27.;
    let k = cores();
    let fonte = mono(12.5);
    let total = c.opcoes.len();
    let de = c.escolha.saturating_sub(VISIVEIS - 1).min(total.saturating_sub(VISIVEIS));
    let vistos = &c.opcoes[de..(de + VISIVEIS).min(total)];
    let larguras = vistos.iter().map(|(n, d)| ui.painter().layout_no_wrap(n.clone(), fonte.clone(), k.texto).size().x + if d.is_empty() { 0. } else { (d.chars().count() as f32 * 6.5).min(220.) + 18. });
    let tamanho = vec2(larguras.fold(140., f32::max).min(460.) + 24., vistos.len() as f32 * ALTO + 10.);
    let tela = ui.ctx().content_rect().shrink(8.);
    let mut canto = pos2(cursor.left() - 10., cursor.bottom() + 6.);
    if canto.y + tamanho.y > tela.bottom() {
        canto.y = cursor.top() - 6. - tamanho.y;
    }
    canto.x = canto.x.min(tela.right() - tamanho.x).max(tela.left());
    let mut clicada = None;
    Area::new(id.with("completar")).order(Order::Tooltip).fixed_pos(canto).constrain(false).show(ui.ctx(), |ui| {
        let (tudo, _) = ui.allocate_exact_size(tamanho, Sense::hover());
        ui.painter().add(k.sombra_alta().as_shape(tudo, CornerRadius::same(10)));
        ui.painter().rect(tudo, 10, k.flutuante, Stroke::new(1., k.linha_forte), egui::StrokeKind::Inside);
        for (i, (nome, detalhe)) in vistos.iter().enumerate() {
            let r = Rect::from_min_size(tudo.min + vec2(5., 5. + i as f32 * ALTO), vec2(tudo.width() - 10., ALTO));
            let resp = ui.interact(r, id.with(("opcao", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::ListItem, true, nome.as_str()));
            if resp.is_pointer_button_down_on() || resp.clicked() {
                clicada = Some(de + i);
            }
            if de + i == c.escolha || resp.hovered() {
                ui.painter().rect_filled(r, RAIO_ITEM, if de + i == c.escolha { k.escolhido } else { k.realce });
            }
            let fim = base::pecas::escrever(ui.painter(), r.shrink2(vec2(8., 0.)), nome, fonte.clone(), k.texto);
            base::pecas::escrever_fim(ui.painter(), Rect::from_min_max(pos2(fim + 14., r.top()), r.max - vec2(8., 0.)), detalhe, normal(12.), k.apagado);
        }
    });
    clicada
}

struct Depois<'a> {
    resp: Response,
    galley: Arc<Galley>,
    canto: Pos2,
    cursor: Option<usize>,
    sabe: &'a Sabe,
    sugestoes: &'a [&'a str],
}

/// O que vem depois de o campo ser mostrado, igual nos dois. Devolve se o texto mudou.
fn terminar(ui: &mut Ui, id: Id, texto: &mut String, mut c: Completar, d: Depois<'_>) -> bool {
    let mut mudou = false;
    let foco = ui.memory(|m| m.has_focus(id));
    match d.cursor.filter(|_| foco) {
        Some(n) if d.resp.changed() => c = procurar(texto, n, d.sabe, d.sugestoes).unwrap_or_default(),
        // O cursor saiu de onde estava: a lista não serve mais.
        Some(n) if c.aberto && n != c.trecho.end => c.aberto = false,
        None if c.aberto && !foco => c.aberto = false,
        _ => {}
    }
    if c.aberto {
        let onde = d.galley.pos_from_cursor(CCursor::new(c.trecho.start)).translate(d.canto.to_vec2());
        if let Some(i) = ver_lista(ui, id, &mut c, onde) {
            aceitar(ui.ctx(), id, texto, &c, i);
            c.aberto = false;
            mudou = true;
        }
    } else if let Some(p) = d.resp.hover_pos().filter(|_| !ui.input(|i| i.pointer.any_down())) {
        let dentro = p - d.canto;
        let n = d.galley.cursor_from_pos(dentro).index.0;
        // Depois do fim da linha não há nada embaixo do mouse.
        let perto = [n, n.saturating_sub(1)].into_iter().find(|n| {
            let (a, b) = (d.galley.pos_from_cursor(CCursor::new(*n)), d.galley.pos_from_cursor(CCursor::new(*n + 1)));
            a.top() <= dentro.y && dentro.y <= a.bottom() && a.left() <= dentro.x && dentro.x <= b.left().max(a.left())
        });
        if let Some(nome) = perto.and_then(|n| variavel_em(texto, n)) {
            d.resp.clone().on_hover_ui_at_pointer(|ui| explicar(ui, d.sabe, &nome));
        }
    }
    ui.data_mut(|m| m.insert_temp(id.with("completar"), Arc::new(c)));
    mudou
}

fn guardado(ui: &Ui, id: Id) -> Completar {
    ui.data(|m| m.get_temp::<Arc<Completar>>(id.with("completar"))).map(|c| (*c).clone()).unwrap_or_default()
}

// ---- uma linha ----

pub struct Escrita<'a> {
    pub texto: &'a mut String,
    pub dica: &'a str,
    /// O nome para o leitor de tela. Vazio usa a dica.
    pub nome: &'a str,
    pub sabe: &'a Sabe,
    pub sugestoes: &'a [&'a str],
    pub senha: bool,
    pub fonte: FontId,
    pub cor: Option<Color32>,
}

pub struct Saida {
    pub resp: Response,
    pub mudou: bool,
    pub entrou: bool,
}

impl<'a> Escrita<'a> {
    pub fn nova(texto: &'a mut String, dica: &'a str, sabe: &'a Sabe) -> Self {
        Self { texto, dica, nome: "", sabe, sugestoes: &[], senha: false, fonte: mono(12.5), cor: None }
    }
    pub fn nome(mut self, n: &'a str) -> Self {
        self.nome = n;
        self
    }
    pub fn sugestoes(mut self, s: &'a [&'a str]) -> Self {
        self.sugestoes = s;
        self
    }
    pub fn senha(mut self, s: bool) -> Self {
        self.senha = s;
        self
    }
    pub fn fonte(mut self, f: FontId) -> Self {
        self.fonte = f;
        self
    }
    pub fn cor(mut self, c: Color32) -> Self {
        self.cor = Some(c);
        self
    }

    /// Só o texto, sem moldura: quem chama desenha em volta.
    pub fn ver(self, ui: &mut Ui, id: Id, onde: Rect) -> Saida {
        let c = cores();
        let cor = self.cor.unwrap_or(c.texto);
        let mut lista = guardado(ui, id);
        let foco = ui.memory(|m| m.has_focus(id));
        let mut mudou = foco && teclas_da_lista(ui, id, self.texto, &mut lista);
        let entrou = foco && !mudou && ui.input(|i| i.key_pressed(Key::Enter) && i.modifiers.is_none());
        // O campo cresce até a altura toda, para o clique em qualquer lugar servir.
        let moldura = ui.interact(onde, id.with("moldura"), Sense::click()).on_hover_cursor(CursorIcon::Text);
        if moldura.clicked() {
            por_cursor(ui.ctx(), id, self.texto.chars().count());
        }
        let mut filho = ui.new_child(UiBuilder::new().max_rect(onde).layout(Layout::left_to_right(Align::Center)));
        filho.set_clip_rect(ui.clip_rect().intersect(onde.expand2(vec2(1., 4.))));
        let (fonte, sabe, senha) = (self.fonte.clone(), self.sabe, self.senha);
        let mut desenhar = |ui: &Ui, t: &dyn egui::TextBuffer, _: f32| {
            let mut job = LayoutJob::default();
            if senha && !t.as_str().contains("{{") {
                job.append(&"•".repeat(t.as_str().chars().count()), 0., formato(&fonte, cor));
            } else {
                // Uma quebra de linha colada aqui aparece como sinal, em vez de esconder o resto.
                por_trecho(&mut job, &t.as_str().replace('\n', "⏎").replace('\r', "␍"), &fonte, cor, sabe);
            }
            job.wrap.max_width = f32::INFINITY;
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let saida = TextEdit::singleline(self.texto)
            .id(id)
            .frame(Frame::NONE)
            .margin(egui::Margin::ZERO)
            .font(self.fonte.clone())
            .hint_text(RichText::new(self.dica).font(self.fonte.clone()).color(com_alfa(c.apagado, 0.75)))
            .align(Align2::LEFT_CENTER)
            .desired_width(onde.width())
            .lock_focus(lista.aberto)
            .layouter(&mut desenhar)
            .show(&mut filho);
        let resp: Response = saida.response.response.clone();
        mudou |= resp.changed();
        let nome = if self.nome.is_empty() { self.dica } else { self.nome };
        ui.ctx().accesskit_node_builder(id, |n| n.set_label(nome));
        let cursor = saida.cursor_range.map(|r| r.primary.index.0);
        mudou |= terminar(ui, id, self.texto, lista, Depois { resp: resp.clone(), galley: saida.galley, canto: saida.galley_pos, cursor, sabe: self.sabe, sugestoes: self.sugestoes });
        Saida { resp, mudou, entrou }
    }

    /// Com a moldura de um campo, na largura que sobra ou na pedida.
    pub fn em_campo(self, ui: &mut Ui, id: Id, largura: f32) -> Saida {
        let c = cores();
        let (onde, _) = ui.allocate_exact_size(vec2(largura.min(ui.available_width()), base::tema::ALTURA), Sense::hover());
        let foco = ui.memory(|m| m.has_focus(id));
        let t = ui.ctx().animate_bool_with_time(id.with("foco"), foco, 0.1);
        ui.painter().rect(onde, 9, if c.escuro { misturar(c.painel, c.elevado, 0.55) } else { c.elevado }, Stroke::new(1. + 0.5 * t, misturar(c.linha, c.destaque, t)), egui::StrokeKind::Inside);
        self.ver(ui, id, onde.shrink2(vec2(10., 1.)))
    }
}

// ---- várias linhas ----

/// Uma folha de texto com número de linha, cores e variáveis. Com `texto` só para leitura também
/// serve, porque dá para escolher e copiar.
pub struct Folha<'a> {
    pub lingua: Option<&'static Linguagem>,
    pub sabe: Option<&'a Sabe>,
    pub quebrar: bool,
    pub dica: &'a str,
    pub nome: &'a str,
    /// A linha com problema, contada de 1.
    pub erro: Option<usize>,
    /// Trechos acesos, em bytes, e qual deles é o atual.
    pub achados: &'a [Range<usize>],
    pub atual: Option<usize>,
    /// Rola até o achado atual.
    pub ir: bool,
}

impl Default for Folha<'_> {
    fn default() -> Self {
        Self { lingua: None, sabe: None, quebrar: true, dica: "", nome: "Texto", erro: None, achados: &[], atual: None, ir: false }
    }
}

#[derive(Default)]
struct Pronta {
    chave: u64,
    galley: Option<Arc<Galley>>,
}

const FONTE: f32 = 12.5;

impl Folha<'_> {
    fn job(&self, t: &str) -> LayoutJob {
        let c = cores();
        let fonte = mono(FONTE);
        let mut job = LayoutJob::default();
        let mut estado = Estado::default();
        let nada = Sabe::default();
        let linhas_grandes = t.len() > 2 << 20;
        if t.is_empty() {
            // Sem isto a linha vazia não tem altura, e o número dela sai do lugar.
            job.append("", 0., formato(&fonte, c.texto));
        }
        for linha in t.split_inclusive('\n') {
            let mut fim = 0;
            // Numa linha enorme, como JSON apertado, a cor custaria mais do que ajuda.
            if let Some(l) = self.lingua.filter(|_| !linhas_grandes && linha.len() < 200_000) {
                let corpo = linha.trim_end_matches(['\n', '\r']);
                for (r, classe) in l.pintar(corpo, &mut estado) {
                    let cor = if classe == Classe::Normal { c.texto } else { classe.cor() };
                    match self.sabe {
                        Some(s) => por_trecho(&mut job, &linha[r.clone()], &fonte, cor, s),
                        None => job.append(&linha[r.clone()], 0., formato(&fonte, cor)),
                    }
                    fim = r.end;
                }
            }
            if self.sabe.is_some() && linha[fim..].contains("{{") {
                por_trecho(&mut job, &linha[fim..], &fonte, c.texto, self.sabe.unwrap_or(&nada));
            } else {
                job.append(&linha[fim..], 0., formato(&fonte, c.texto));
            }
        }
        job
    }

    /// O editor inteiro dentro de `onde`. Devolve se o texto mudou.
    pub fn ver(&self, ui: &mut Ui, id: Id, onde: Rect, texto: &mut String) -> Saida {
        self.ver_em(ui, id, onde, texto, true)
    }

    pub fn ler(&self, ui: &mut Ui, id: Id, onde: Rect, texto: &str) {
        let mut t = texto;
        self.mostrar(ui, id, onde, &mut t, None);
    }

    fn ver_em(&self, ui: &mut Ui, id: Id, onde: Rect, texto: &mut String, _: bool) -> Saida {
        let mut lista = guardado(ui, id);
        let foco = ui.memory(|m| m.has_focus(id));
        let mut mudou = foco && (teclas_da_lista(ui, id, texto, &mut lista) || recuar(ui, id, texto));
        let (resp, galley, canto, cursor) = self.mostrar(ui, id, onde, texto, Some(lista.aberto));
        mudou |= resp.changed();
        let vazio = Sabe::default();
        mudou |= terminar(ui, id, texto, lista, Depois { resp: resp.clone(), galley, canto, cursor, sabe: self.sabe.unwrap_or(&vazio), sugestoes: &[] });
        Saida { resp, mudou, entrou: false }
    }

    fn mostrar(&self, ui: &mut Ui, id: Id, onde: Rect, texto: &mut dyn egui::TextBuffer, edita: Option<bool>) -> (Response, Arc<Galley>, Pos2, Option<usize>) {
        let c = cores();
        let linhas = texto.as_str().bytes().filter(|b| *b == b'\n').count() + 1;
        let algarismo = ui.fonts_mut(|f| f.glyph_width(&mono(11.), '0'));
        let margem = (linhas.max(100).ilog10() + 1) as f32 * algarismo + 22.;
        let guardada: Arc<Mutex<Pronta>> = ui.data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<Pronta>>>(id.with("pronta")).clone());
        let mut desenhar = |ui: &Ui, t: &dyn egui::TextBuffer, largura: f32| {
            let largura = if self.quebrar { largura } else { f32::INFINITY };
            let mut h = DefaultHasher::new();
            (t.as_str(), largura.to_bits(), c.escuro, self.lingua.map(std::ptr::from_ref), ui.ctx().pixels_per_point().to_bits()).hash(&mut h);
            if let Some(s) = self.sabe {
                MARCA.captures_iter(t.as_str()).for_each(|m| s.conhece(&m[1]).hash(&mut h));
            }
            let chave = h.finish();
            let mut g = guardada.lock().unwrap();
            if let Some(p) = g.galley.as_ref().filter(|_| g.chave == chave) {
                return p.clone();
            }
            let mut job = self.job(t.as_str());
            job.wrap.max_width = largura;
            let p = ui.fonts_mut(|f| f.layout_job(job));
            *g = Pronta { chave, galley: Some(p.clone()) };
            p
        };
        let mut filho = ui.new_child(UiBuilder::new().max_rect(onde).layout(Layout::top_down(Align::Min)));
        filho.set_clip_rect(ui.clip_rect().intersect(onde));
        let fora = ScrollArea::both().id_salt(id.with("rolagem")).auto_shrink(false).max_height(onde.height()).min_scrolled_height(onde.height()).show(&mut filho, |ui| {
            let visivel = ui.clip_rect();
            // Um ponto de folga: num canto quebrado, o arredondamento faria aparecer uma barra de rolagem à toa.
            let livre = (ui.available_width() - margem - 13.).floor();
            let topo = ui.min_rect().min;
            let area = Rect::from_min_size(topo + vec2(margem, 8.), vec2(livre, onde.height() - 16.));
            let mut u = ui.new_child(UiBuilder::new().max_rect(area).layout(Layout::top_down(Align::Min)));
            // O fundo dos achados vai por baixo do texto, então reserva o lugar dele antes.
            let fundos = u.painter().add(egui::Shape::Noop);
            let mut caixa = TextEdit::multiline(texto)
                .id(id)
                .frame(Frame::NONE)
                .margin(egui::Margin::ZERO)
                .font(mono(FONTE))
                .hint_text(RichText::new(self.dica).font(mono(FONTE)).color(com_alfa(c.apagado, 0.75)))
                .desired_width(if self.quebrar { livre } else { f32::INFINITY })
                .desired_rows(1)
                .min_size(vec2(livre, onde.height() - 18.))
                .lock_focus(true)
                .layouter(&mut desenhar);
            if edita.is_none() {
                caixa = caixa.text_color(c.texto);
            }
            let s = caixa.show(&mut u);
            let (g, canto) = (s.galley.clone(), s.galley_pos);
            ui.allocate_rect(Rect::from_min_max(topo, pos2(canto.x + g.size().x.max(livre) + 12., canto.y + g.size().y.max(onde.height() - 18.) + 8.)), Sense::hover());
            let p = ui.painter().clone();
            // Números e fundos só do que está à vista.
            let mut numero = 1;
            let mut comeco = true;
            let coluna = visivel.left() + margem - 12.;
            let atras = Rect::from_min_max(pos2(visivel.left(), visivel.top()), pos2(visivel.left() + margem - 4., visivel.bottom()));
            p.rect_filled(atras, 0., ui.visuals().panel_fill.gamma_multiply(0.));
            for linha in &g.rows {
                let (alto, baixo) = (canto.y + linha.min_y(), canto.y + linha.max_y());
                if baixo >= visivel.top() && alto <= visivel.bottom() && comeco {
                    let ruim = self.erro == Some(numero);
                    if ruim {
                        p.rect_filled(Rect::from_min_max(pos2(visivel.left(), alto), pos2(visivel.right(), baixo)), 0., com_alfa(c.ruim.cor, 0.12));
                    }
                    p.text(pos2(coluna, (alto + baixo) / 2.), Align2::RIGHT_CENTER, numero, mono(11.), if ruim { c.ruim.texto } else { com_alfa(c.apagado, 0.7) });
                }
                comeco = linha.ends_with_newline;
                numero += usize::from(comeco);
            }
            if !self.achados.is_empty() {
                let t = texto.as_str();
                let mut formas = Vec::new();
                let (mut byte, mut letra) = (0, 0);
                for (i, r) in self.achados.iter().enumerate() {
                    letra += t[byte..r.start].chars().count();
                    let fim = letra + t[r.clone()].chars().count();
                    let (a, b) = (g.pos_from_cursor(CCursor::new(letra)), g.pos_from_cursor(CCursor::new(fim)));
                    let onde = Rect::from_min_max(a.min, pos2(if (b.top() - a.top()).abs() < 1. { b.left() } else { a.left() + 60. }, a.bottom())).translate(canto.to_vec2());
                    let este = self.atual == Some(i);
                    if este && self.ir {
                        ui.scroll_to_rect(onde.expand2(vec2(60., 80.)), None);
                    }
                    if onde.intersects(visivel) {
                        formas.push(egui::Shape::rect_filled(onde.expand2(vec2(1., 1.)), 3., com_alfa(c.aviso.cor, if este { 0.55 } else { 0.25 })));
                    }
                    (byte, letra) = (r.start, letra);
                }
                p.set(fundos, egui::Shape::Vec(formas));
            }
            let resp: Response = s.response.response.clone();
            (resp, g, canto, s.cursor_range.map(|r| r.primary.index.0))
        });
        ui.ctx().accesskit_node_builder(id, |n| n.set_label(self.nome));
        fora.inner
    }
}

/// Enter mantém o recuo da linha e abre as chaves. Tab põe dois espaços.
fn recuar(ui: &Ui, id: Id, texto: &mut String) -> bool {
    let (enter, tab, menos) = ui.input(|i| (i.key_pressed(Key::Enter) && i.modifiers.is_none(), i.key_pressed(Key::Tab) && i.modifiers.is_none(), i.key_pressed(Key::Tab) && i.modifiers.shift_only()));
    if !enter && !tab && !menos {
        return false;
    }
    let Some(sel) = TextEditState::load(ui.ctx(), id).and_then(|e| e.cursor.char_range()) else { return false };
    let r = sel.as_sorted_char_range();
    let r = r.start.0..r.end.0;
    let b = fatia(texto, r.clone());
    let come = |k| ui.input_mut(|i| i.consume_key(if menos { Modifiers::SHIFT } else { Modifiers::NONE }, k));
    let comeco = texto[..b.start].rfind('\n').map_or(0, |i| i + 1);
    if enter {
        come(Key::Enter);
        let linha = &texto[comeco..b.start];
        let recuo: String = linha.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let abre = linha.trim_end().ends_with(['{', '[']) && !linha.trim_end().ends_with("{{");
        let fecha = abre && texto[b.end..].trim_start_matches(' ').starts_with(['}', ']']);
        let mais = if abre { "  " } else { "" };
        let novo = format!("\n{recuo}{mais}{}", if fecha { format!("\n{recuo}") } else { String::new() });
        texto.replace_range(b, &novo);
        por_cursor(ui.ctx(), id, r.start + 1 + recuo.chars().count() + mais.len());
        return true;
    }
    come(Key::Tab);
    if texto[b.clone()].contains('\n') || menos {
        // Várias linhas escolhidas vão juntas.
        let antes = texto[comeco..b.end].to_owned();
        let depois: Vec<String> = antes.split('\n').map(|l| if menos { l.strip_prefix("  ").or_else(|| l.strip_prefix(' ')).or_else(|| l.strip_prefix('\t')).unwrap_or(l).to_owned() } else if l.is_empty() { String::new() } else { format!("  {l}") }).collect();
        let depois = depois.join("\n");
        let de = texto[..comeco].chars().count();
        let ate = de + depois.chars().count();
        texto.replace_range(comeco..b.end, &depois);
        let mut e = TextEditState::load(ui.ctx(), id).unwrap_or_default();
        e.cursor.set_char_range(Some(if r.is_empty() { CCursorRange::one(CCursor::new(ate)) } else { CCursorRange::two(CCursor::new(de), CCursor::new(ate)) }));
        e.store(ui.ctx(), id);
    } else {
        texto.replace_range(b, "  ");
        por_cursor(ui.ctx(), id, r.start + 2);
    }
    true
}

/// Uma dica de tamanho para quem chama saber quanto pedir.
pub fn altura_de(linhas: usize) -> f32 {
    linhas as f32 * 16.5 + 20.
}

/// Um texto pequeno com as variáveis marcadas, só para mostrar.
pub fn pintar_com_variaveis(ui: &Ui, onde: Rect, t: &str, fonte: &FontId, cor: Color32, sabe: &Sabe) -> f32 {
    let mut job = LayoutJob::default();
    por_trecho(&mut job, t, fonte, cor, sabe);
    job.wrap = egui::text::TextWrapping::truncate_at_width(onde.width());
    let g = ui.fonts_mut(|f| f.layout_job(job));
    let s: Vec2 = g.size();
    ui.painter().galley(pos2(onde.left(), onde.center().y - s.y / 2.), g, cor);
    onde.left() + s.x
}

/// Um rótulo pequeno em cima de um campo.
pub fn rotulo(ui: &mut Ui, t: &str) {
    ui.add_space(2.);
    ui.label(RichText::new(t).font(media(12.5)).color(cores().suave));
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::nucleo::variaveis::{Escopo, Variavel};

    fn sabe() -> Sabe {
        let v = |t: &str| Variavel { valor: t.into(), secreta: false, escopo: Escopo::Ambiente, origem: "e".into(), dono: "e".into(), perdidas: vec![] };
        Sabe(Arc::new([("base".to_owned(), v("http://a")), ("basico".to_owned(), v("1")), ("urlbase".to_owned(), v("2"))].into()))
    }

    #[test]
    fn completa_a_variavel_em_volta_do_cursor() {
        let s = sabe();
        let c = procurar("ç{{bas", 6, &s, &[]).unwrap();
        assert_eq!((c.trecho.clone(), c.opcoes.iter().map(|o| o.0.as_str()).collect::<Vec<_>>()), (1..6, vec!["base", "basico", "urlbase"]));
        assert!(procurar("{{base}}", 8, &s, &[]).is_none() && procurar("{{zzz", 5, &s, &[]).is_none());
        assert_eq!(procurar("a {{", 4, &s, &[]).unwrap().opcoes.len(), 3 + DINAMICAS.len());
        let ctx = egui::Context::default();
        let mut t = String::from("ç{{bas}}/x");
        aceitar(&ctx, Id::unique("a"), &mut t, &Completar { trecho: 1..6, opcoes: c.opcoes, variavel: true, ..Default::default() }, 1);
        assert_eq!(t, "ç{{basico}}/x");
        let c = procurar("cont", 4, &s, &["Accept", "Content-Type", "X-Content"]).unwrap();
        assert_eq!(c.opcoes[0].0, "Content-Type");
        assert_eq!(c.opcoes.len(), 2);
    }

    #[test]
    fn acha_a_variavel_pela_letra() {
        assert_eq!(variavel_em("é{{ a.b }}c", 3).as_deref(), Some("a.b"));
        assert_eq!(variavel_em("é{{ a.b }}c", 0), None);
        assert_eq!(variavel_em("é{{ a.b }}c", 10), None);
    }
}
