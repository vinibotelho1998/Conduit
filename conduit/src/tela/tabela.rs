//! A lista de nome e valor: params, headers, formulários e variáveis. Tem sempre uma linha vazia no
//! fim, e também dá para editar tudo como texto.
use super::escrita::{Escrita, Folha, Sabe, por_cursor};
use crate::nucleo::modelo::Linha;
use base::{
    codigo::Linguagem,
    cor::com_alfa,
    icones::{self, Icone},
    pecas::{self, Botao, dica},
    sistema,
    tema::{cores, mono, normal},
};
use egui::{Align, CursorIcon, Id, Layout, Rect, ScrollArea, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use std::path::PathBuf;

pub struct Tabela<'a> {
    pub chave: &'a str,
    pub valor: &'a str,
    pub nomes: &'a [&'a str],
    /// O que sugerir no valor, conforme o nome.
    pub valores: fn(&str) -> &'static [&'static str],
    /// Cada linha pode ser secreta e ir para o cofre.
    pub segredo: bool,
    /// Cada linha pode ser um arquivo.
    pub arquivo: bool,
    pub sabe: &'a Sabe,
    /// Um aviso para a linha, se houver.
    pub aviso: &'a dyn Fn(&Linha) -> Option<String>,
}

fn nada(_: &str) -> &'static [&'static str] {
    &[]
}

impl<'a> Tabela<'a> {
    pub fn nova(chave: &'a str, valor: &'a str, sabe: &'a Sabe) -> Self {
        Self { chave, valor, nomes: &[], valores: nada, segredo: false, arquivo: false, sabe, aviso: &|_| None }
    }
}

const ALTA: f32 = 36.;
const OCULTO: &str = "••••••••";

pub fn como_texto(v: &[Linha]) -> String {
    v.iter().filter(|l| !l.vazia()).map(|l| format!("{}{}: {}\n", if l.ligada { "" } else { "# " }, l.chave, if l.secreta { OCULTO.into() } else { l.valor.replace('\n', "\\n") })).collect()
}

/// O texto volta a ser lista. O que já existia guarda o que não aparece no texto, como o segredo.
pub fn de_texto(t: &str, antes: &[Linha]) -> Vec<Linha> {
    let mut sobra: Vec<&Linha> = antes.iter().collect();
    t.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let (ligada, l) = match l.trim_start().strip_prefix('#') {
                Some(r) => (false, r.trim_start()),
                None => (true, l),
            };
            let (k, v) = l.split_once(':').unwrap_or((l, ""));
            let (k, v) = (k.trim(), v.strip_prefix(' ').unwrap_or(v).trim_end_matches('\r'));
            let velha = sobra.iter().position(|x| x.chave == k).map(|i| sobra.remove(i));
            let mut n = velha.cloned().unwrap_or_else(|| Linha::nova(k, ""));
            n.ligada = ligada;
            if v != OCULTO {
                n.valor = v.replace("\\n", "\n");
            }
            n
        })
        .collect()
}

impl Tabela<'_> {
    /// Um botão para trocar entre lista e texto, para pôr no canto que se quiser.
    pub fn troca(ui: &mut Ui, id: Id, linhas: &[Linha]) {
        let ligado = ui.data(|d| d.get_temp::<String>(id.with("texto"))).is_some();
        if Botao::so_icone(if ligado { Icone::Lista } else { Icone::ArquivoTexto }, if ligado { "Editar em lista" } else { "Editar como texto" }).leve().pequeno().ativo(ligado).ver(ui).clicked() {
            let t = como_texto(linhas);
            ui.data_mut(|d| if ligado { d.remove::<String>(id.with("texto")); } else { d.insert_temp(id.with("texto"), t); });
        }
    }

    /// A lista inteira em `onde`. Devolve se algo mudou.
    pub fn ver(&self, ui: &mut Ui, id: Id, onde: Rect, linhas: &mut Vec<Linha>) -> bool {
        if let Some(mut t) = ui.data(|d| d.get_temp::<String>(id.with("texto"))) {
            let f = Folha { lingua: Linguagem::do_nome("yaml"), sabe: Some(self.sabe), dica: "nome: valor, um por linha. Comece com # para desligar.", nome: "Lista como texto", quebrar: false, ..Default::default() };
            let mudou = f.ver(ui, id.with("folha"), onde, &mut t).mudou;
            if mudou {
                *linhas = de_texto(&t, linhas);
                ui.data_mut(|d| d.insert_temp(id.with("texto"), t));
            }
            return mudou;
        }
        let mut u = ui.new_child(UiBuilder::new().max_rect(onde).layout(Layout::top_down(Align::Min)));
        u.set_clip_rect(ui.clip_rect().intersect(onde));
        ScrollArea::vertical().id_salt(id.with("rolagem")).auto_shrink(false).max_height(onde.height()).min_scrolled_height(onde.height()).show(&mut u, |ui| self.solta(ui, id, linhas)).inner
    }

    /// Só as linhas, dentro de uma rolagem que já existe.
    pub fn solta(&self, ui: &mut Ui, id: Id, linhas: &mut Vec<Linha>) -> bool {
        ui.spacing_mut().item_spacing.y = 0.;
        let c = cores();
        let mut mudou = false;
        let mut tirar = None;
        let mut levar: Option<(usize, usize)> = None;
        // Linha vazia no meio some quando se sai dela, para sobrar só a do fim.
        let n = linhas.len();
        for i in 0..=n {
            let extra = i == n;
            if extra && linhas.last().is_some_and(Linha::vazia) {
                break;
            }
            let mut nova = Linha::nova("", "");
            let l = if extra { &mut nova } else { &mut linhas[i] };
            let eu = id.with(i);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ALTA), Sense::hover());
            if !ui.is_rect_visible(r) {
                continue;
            }
            let (id_nome, id_valor) = (eu.with("nome"), eu.with("valor"));
            let sobre = ui.rect_contains_pointer(r);
            let foco = ui.memory(|m| m.focused()).filter(|f| *f == id_nome || *f == id_valor);
            let p = ui.painter().clone();
            if foco.is_some() || sobre {
                p.rect_filled(r.shrink2(vec2(2., 1.)), 7, if foco.is_some() { c.realce } else { com_alfa(c.realce, 0.5) });
            }
            p.hline(r.shrink2(vec2(10., 0.)).x_range(), r.bottom() - 0.5, Stroke::new(1., com_alfa(c.linha, 0.7)));
            let botoes = 30. + if self.segredo { 28. } else { 0. } + if self.arquivo { 28. } else { 0. };
            if !extra {
                let pega = Rect::from_min_size(r.min, vec2(16., ALTA));
                let arrasto = ui.interact(pega, eu.with("pega"), Sense::drag()).on_hover_cursor(CursorIcon::Grab);
                if sobre || arrasto.dragged() {
                    icones::pintar(&p, pega, Icone::Arrastar, 12., c.apagado);
                }
                arrasto.dnd_set_drag_payload((id, i));
                let alvo = ui.interact(r, eu.with("alvo"), Sense::hover());
                if alvo.dnd_hover_payload::<(Id, usize)>().is_some_and(|v| v.0 == id && v.1 != i) {
                    let embaixo = ui.input(|x| x.pointer.interact_pos()).is_some_and(|m| m.y > r.center().y);
                    p.hline(r.x_range(), if embaixo { r.bottom() } else { r.top() }, Stroke::new(2., c.destaque));
                }
                if let Some(v) = alvo.dnd_release_payload::<(Id, usize)>().filter(|v| v.0 == id) {
                    let embaixo = ui.input(|x| x.pointer.interact_pos()).is_some_and(|m| m.y > r.center().y);
                    levar = Some((v.1, if embaixo { i + 1 } else { i }));
                }
                let caixa = Rect::from_center_size(pos2(r.left() + 26., r.center().y), vec2(18., 18.));
                let marca = ui.interact(caixa.expand(3.), eu.with("ligada"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                marca.widget_info(|| egui::WidgetInfo::selected(egui::accesskit::Role::CheckBox, true, l.ligada, format!("Usar {}", l.chave)));
                if marca.clicked() {
                    l.ligada = !l.ligada;
                    mudou = true;
                }
                if l.ligada {
                    p.rect_filled(caixa.shrink(1.), 5, c.destaque);
                    icones::pintar(&p, caixa, Icone::Certo, 12., c.sobre_destaque);
                } else {
                    p.rect_stroke(caixa.shrink(1.5), 5, Stroke::new(1.2, if marca.hovered() { c.suave } else { c.apagado }), egui::StrokeKind::Inside);
                }
            }
            let meio = r.left() + 42. + (r.width() - 42. - botoes) * 0.36;
            let nome = Rect::from_min_max(pos2(r.left() + 44., r.top()), pos2(meio - 10., r.bottom() - 1.));
            let valor = Rect::from_min_max(pos2(meio + 10., r.top()), pos2(r.right() - botoes - 6., r.bottom() - 1.));
            p.vline(meio, r.y_range(), Stroke::new(1., com_alfa(c.linha, 0.7)));
            let cor = if l.ligada { c.texto } else { c.apagado };
            // Cada campo com um nome só dele, para quem usa leitor de tela saber em que linha está.
            let nome_do_nome = if extra { "Novo nome".to_owned() } else { format!("Nome {}", i + 1) };
            let mut m = Escrita::nova(&mut l.chave, self.chave, self.sabe).nome(&nome_do_nome).sugestoes(self.nomes).cor(cor).ver(ui, id_nome, nome).mudou;
            let sugestoes = (self.valores)(&l.chave);
            let nome_do_valor = if extra { "Novo valor".to_owned() } else if l.chave.is_empty() { format!("Valor {}", i + 1) } else { format!("Valor de {}", l.chave) };
            if !extra && l.e_arquivo() {
                let nome = if l.valor.is_empty() { "Escolher arquivo".into() } else { PathBuf::from(&l.valor).file_name().map_or(l.valor.clone(), |f| f.to_string_lossy().into_owned()) };
                pecas::em_fila(ui, valor.shrink2(vec2(0., 4.)), |ui| {
                    let falta = !l.valor.is_empty() && !l.valor.contains("{{") && !std::path::Path::new(&l.valor).is_file() && std::path::Path::new(&l.valor).is_absolute();
                    let b = Botao::novo(nome).icone(if falta { Icone::Alerta } else { Icone::Arquivo }).pequeno().dica(if falta { format!("Este arquivo não existe mais: {}", l.valor) } else { l.valor.clone() }).ver(ui);
                    if b.clicked() {
                        pedir_arquivo(ui, eu);
                    }
                });
                if let Some(p) = arquivo_que_veio(ui, eu) {
                    l.valor = p;
                    m = true;
                }
            } else {
                m |= Escrita::nova(&mut l.valor, self.valor, self.sabe).nome(&nome_do_valor).sugestoes(sugestoes).senha(l.secreta && foco != Some(id_valor)).cor(cor).ver(ui, id_valor, valor).mudou;
            }
            if !extra {
                pecas::do_fim(ui, Rect::from_min_max(pos2(r.right() - botoes, r.top()), r.max), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.;
                    if (sobre || foco.is_some()) && Botao::so_icone(Icone::Fechar, format!("Tirar {}", l.chave)).leve().altura(26.).ver(ui).clicked() {
                        tirar = Some(i);
                    } else if !sobre && foco.is_none() {
                        ui.add_space(26.);
                    }
                    if self.segredo && (sobre || foco.is_some() || l.secreta) && Botao::so_icone(Icone::Cadeado, if l.secreta { "É secreta: fica no cofre, fora dos arquivos" } else { "Guardar no cofre, fora dos arquivos" }).leve().altura(26.).ativo(l.secreta).ver(ui).clicked() {
                        l.secreta = !l.secreta;
                        m = true;
                    }
                    let arquivo = l.e_arquivo();
                    if self.arquivo && (sobre || foco.is_some() || arquivo) && Botao::so_icone(Icone::Arquivo, if arquivo { "Voltar a ser texto" } else { "Mandar um arquivo" }).leve().altura(26.).ativo(arquivo).ver(ui).clicked() {
                        l.virar_arquivo(!arquivo);
                        if arquivo {
                            l.valor.clear();
                        } else {
                            pedir_arquivo(ui, eu);
                        }
                        m = true;
                    }
                });
                if let Some(t) = (self.aviso)(l) {
                    let onde = Rect::from_center_size(pos2(r.right() - botoes - 14., r.center().y), vec2(20., 20.));
                    icones::pintar(&p, onde, Icone::Alerta, 14., c.aviso.texto);
                    dica(ui.interact(onde, eu.with("aviso"), Sense::hover()), &t, None);
                }
            }
            mudou |= m;
            if extra && !nova.vazia() {
                linhas.push(nova);
            } else if !extra && linhas[i].vazia() && foco.is_none() && i + 1 < n && ui.memory(|m| !m.has_focus(id_nome) && !m.has_focus(id_valor)) {
                tirar = Some(i);
            }
        }
        if let Some(i) = tirar.filter(|i| *i < linhas.len()) {
            linhas.remove(i);
            ui.memory_mut(|m| m.stop_text_input());
            mudou = true;
        }
        if let Some((de, para)) = levar.filter(|(d, _)| *d < linhas.len()) {
            let l = linhas.remove(de);
            linhas.insert(if de < para { para - 1 } else { para }.min(linhas.len()), l);
            mudou = true;
        }
        // Clicar embaixo da última linha começa uma nova.
        let resto = ui.available_rect_before_wrap();
        if resto.height() > 20. {
            let r = ui.allocate_rect(resto.with_max_y(resto.bottom() - 2.), Sense::click());
            if r.clicked() {
                por_cursor(ui.ctx(), id.with(linhas.iter().position(Linha::vazia).unwrap_or(linhas.len())).with("nome"), 0);
            }
        }
        mudou
    }
}

type Veio = std::sync::Arc<std::sync::Mutex<Option<String>>>;

/// Abre a escolha de arquivo fora do desenho, e deixa a resposta para o próximo quadro.
pub fn pedir_arquivo(ui: &Ui, id: Id) {
    let veio: Veio = ui.data_mut(|d| d.get_temp_mut_or_default::<Veio>(id.with("arquivo")).clone());
    let ctx = ui.ctx().clone();
    std::thread::spawn(move || {
        if let Some(p) = sistema::escolher::arquivo("Escolher arquivo", None, &[]) {
            *veio.lock().unwrap() = Some(p.to_string_lossy().into_owned());
            ctx.request_repaint();
        }
    });
}

pub fn arquivo_que_veio(ui: &Ui, id: Id) -> Option<String> {
    let v = ui.data(|d| d.get_temp::<Veio>(id.with("arquivo")))?;
    v.lock().unwrap().take()
}

/// Um cabeçalho pequeno em cima da tabela, com a troca para texto no fim.
pub fn cabeca(ui: &mut Ui, onde: Rect, texto: &str, id: Id, linhas: &[Linha]) {
    base::pecas::escrever(ui.painter(), onde.shrink2(vec2(14., 0.)), texto, normal(12.), cores().apagado);
    pecas::do_fim(ui, onde.shrink2(vec2(8., 0.)), |ui| Tabela::troca(ui, id, linhas));
}

/// Uma lista só para ler, como os headers da resposta. Devolve o que foi pedido no menu.
pub fn mostrar(ui: &mut Ui, id: Id, onde: Rect, linhas: &[(String, String)], copiou: &mut Option<String>) {
    let c = cores();
    let largura = onde.width();
    let coluna = linhas.iter().map(|(k, _)| ui.painter().layout_no_wrap(k.clone(), mono(12.), c.texto).size().x).fold(90., f32::max).min(largura * 0.42) + 28.;
    let galeys: Vec<_> = linhas.iter().map(|(_, v)| ui.painter().layout(v.clone(), mono(12.), c.texto, (largura - coluna - 40.).max(80.))).collect();
    let alturas: Vec<f32> = galeys.iter().map(|g| (g.size().y + 14.).max(30.)).collect();
    let mut u = ui.new_child(UiBuilder::new().max_rect(onde).layout(Layout::top_down(Align::Min)));
    u.set_clip_rect(ui.clip_rect().intersect(onde));
    base::pecas::linhas_de(&mut u, id, &alturas, None, |ui, i, r| {
        let (k, v) = &linhas[i];
        let resp = ui.interact(r, id.with(("linha", i)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::ListItem, true, format!("{k}: {v}")));
        if resp.hovered() {
            ui.painter().rect_filled(r.shrink2(vec2(6., 1.)), 7, com_alfa(c.realce, 0.7));
        }
        base::pecas::escrever(ui.painter(), Rect::from_min_size(r.min + vec2(14., 0.), vec2(coluna - 24., 30.)), k, mono(12.), c.suave);
        ui.painter().galley(pos2(r.left() + coluna, r.top() + 7.), galeys[i].clone(), c.texto);
        ui.painter().hline(r.shrink2(vec2(12., 0.)).x_range(), r.bottom() - 0.5, Stroke::new(1., com_alfa(c.linha, 0.5)));
        if resp.double_clicked() {
            *copiou = Some(v.clone());
        }
        base::pecas::menu_de_contexto(&resp, |m| {
            if m.item(Icone::Copiar, "Copiar o valor") {
                *copiou = Some(v.clone());
            }
            if m.item(None, "Copiar a linha") {
                *copiou = Some(format!("{k}: {v}"));
            }
            if m.item(None, "Copiar tudo") {
                *copiou = Some(linhas.iter().map(|(k, v)| format!("{k}: {v}\n")).collect());
            }
        });
    });
}

pub const HEADERS: [&str; 30] = [
    "Accept", "Accept-Encoding", "Accept-Language", "Api-Key", "Authorization", "Cache-Control", "Content-Type", "Cookie", "ETag", "Expect", "Forwarded", "Host", "Idempotency-Key", "If-Match", "If-Modified-Since", "If-None-Match", "Origin", "Prefer", "Range", "Referer", "User-Agent", "X-Api-Key",
    "X-Correlation-Id", "X-Csrf-Token", "X-Forwarded-For", "X-Forwarded-Proto", "X-Request-Id", "X-Requested-With", "X-Tenant-Id", "Traceparent",
];

pub fn valores_de_header(nome: &str) -> &'static [&'static str] {
    match nome.to_lowercase().as_str() {
        "accept" | "content-type" => &["application/json", "application/xml", "application/x-www-form-urlencoded", "application/problem+json", "application/octet-stream", "application/pdf", "multipart/form-data", "text/event-stream", "text/plain", "text/html", "text/csv", "*/*"],
        "cache-control" => &["no-cache", "no-store", "max-age=0"],
        "accept-encoding" => &["gzip, deflate, br", "identity"],
        "accept-language" => &["pt-BR,pt;q=0.9", "en-US,en;q=0.9"],
        "authorization" => &["Bearer ", "Basic "],
        "x-requested-with" => &["XMLHttpRequest"],
        "prefer" => &["return=representation", "return=minimal", "respond-async"],
        "x-forwarded-proto" => &["https", "http"],
        _ => &[],
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn vai_para_texto_e_volta() {
        let v = vec![Linha::nova("a", "1: 2"), Linha::segredo("token", "xyz"), Linha::nova("b", "x\ny").desligada(true), Linha::nova("", "")];
        let t = como_texto(&v);
        assert_eq!(t, "a: 1: 2\ntoken: ••••••••\n# b: x\\ny\n");
        assert_eq!(de_texto(&t, &v), v[..3]);
        let n = de_texto("token: novo\nc", &v);
        assert_eq!((n[0].valor.as_str(), n[0].secreta, n[1].chave.as_str()), ("novo", true, "c"));
    }
}
