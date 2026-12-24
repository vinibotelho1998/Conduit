//! Duas respostas lado a lado, com o que mudou marcado.
use super::{
    Conduit,
    abas::Conteudo,
    chegou::{Chegou, tempo},
    historico::endereco_curto,
    resposta::tom_do_status,
};
use base::{
    cor::com_alfa,
    icones::Icone,
    moldura::{ComMoldura, Dialogo},
    pecas::{self, Botao, Corte, Janela, TomDoRecado, escrever, rodape, vazio},
    tema::{Tom, cores, media, mono, mono_forte, normal},
    texto::{data_e_hora, plural},
};
use egui::{Align, Context, CursorIcon, Id, Layout, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use serde_json::Value;
use std::sync::Arc;

pub struct Tela {
    a: Arc<Chegou>,
    b: Arc<Chegou>,
    linhas: Vec<Dupla>,
    textos: (Vec<String>, Vec<String>),
    so_mudou: bool,
    ordenar: bool,
    feito: bool,
    atual: usize,
    ir: bool,
}

/// Uma linha da tela: qual da esquerda, qual da direita, e se são iguais.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Dupla {
    a: Option<usize>,
    b: Option<usize>,
    igual: bool,
}

/// As diferenças pelo caminho mais curto. Quando os dois são diferentes demais, desiste do meio e
/// mostra tudo como trocado.
fn diferencas(a: &[String], b: &[String]) -> Vec<Dupla> {
    const TETO: usize = 3000;
    let inicio = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let fim = a[inicio..].iter().rev().zip(b[inicio..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (ma, mb) = (&a[inicio..a.len() - fim], &b[inicio..b.len() - fim]);
    let (n, m) = (ma.len() as isize, mb.len() as isize);
    let max = (n + m) as usize;
    let mut passos: Vec<(bool, bool)> = Vec::new();
    let mut v = vec![0isize; 2 * TETO.min(max) + 3];
    let meio = (TETO.min(max) + 1) as isize;
    let mut rastro: Vec<Vec<isize>> = Vec::new();
    let mut achou = max == 0;
    'fora: for d in 0..=TETO.min(max) as isize {
        if achou {
            break;
        }
        rastro.push(v[(meio - d - 1) as usize..=(meio + d + 1) as usize].to_vec());
        for k in (-d..=d).step_by(2) {
            let i = (meio + k) as usize;
            let mut x = if k == -d || (k != d && v[i - 1] < v[i + 1]) { v[i + 1] } else { v[i - 1] + 1 };
            while x < n && x - k < m && ma[x as usize] == mb[(x - k) as usize] {
                x += 1;
            }
            v[i] = x;
            if x >= n && x - k >= m {
                achou = true;
                break 'fora;
            }
        }
    }
    if achou {
        let (mut x, mut y) = (n, m);
        for (d, r) in rastro.iter().enumerate().rev() {
            let d = d as isize;
            let k = x - y;
            let em = |k: isize| r[(k + d + 1) as usize];
            let pk = if k == -d || (k != d && em(k - 1) < em(k + 1)) { k + 1 } else { k - 1 };
            let px = if d == 0 { 0 } else { em(pk) };
            let py = px - pk;
            let (cx, cy) = if d == 0 { (0, 0) } else if pk == k + 1 { (px, py + 1) } else { (px + 1, py) };
            while x > cx && y > cy {
                passos.push((true, true));
                (x, y) = (x - 1, y - 1);
            }
            if d > 0 {
                passos.push(if pk == k + 1 { (false, true) } else { (true, false) });
                (x, y) = (px, py);
            }
        }
        passos.reverse();
    } else {
        passos = std::iter::repeat_n((true, false), n as usize).chain(std::iter::repeat_n((false, true), m as usize)).collect();
    }
    let mut s: Vec<Dupla> = (0..inicio).map(|i| Dupla { a: Some(i), b: Some(i), igual: true }).collect();
    let (mut i, mut j) = (inicio, inicio);
    let (mut fora, mut novas): (Vec<usize>, Vec<usize>) = (vec![], vec![]);
    // O que saiu e o que entrou no mesmo ponto ficam na mesma altura.
    let soltar = |s: &mut Vec<Dupla>, fora: &mut Vec<usize>, novas: &mut Vec<usize>| {
        for k in 0..fora.len().max(novas.len()) {
            s.push(Dupla { a: fora.get(k).copied(), b: novas.get(k).copied(), igual: false });
        }
        fora.clear();
        novas.clear();
    };
    for (da, db) in passos {
        match (da, db) {
            (true, true) => {
                soltar(&mut s, &mut fora, &mut novas);
                s.push(Dupla { a: Some(i), b: Some(j), igual: true });
                (i, j) = (i + 1, j + 1);
            }
            (true, false) => {
                fora.push(i);
                i += 1;
            }
            _ => {
                novas.push(j);
                j += 1;
            }
        }
    }
    soltar(&mut s, &mut fora, &mut novas);
    s.extend((0..fim).map(|k| Dupla { a: Some(i + k), b: Some(j + k), igual: true }));
    s
}

fn ordenado(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut c: Vec<_> = m.iter().collect();
            c.sort_by(|a, b| a.0.cmp(b.0));
            Value::Object(c.into_iter().map(|(k, v)| (k.clone(), ordenado(v))).collect())
        }
        Value::Array(v) => v.iter().map(ordenado).collect(),
        v => v.clone(),
    }
}

fn linhas_de(c: &Chegou, ordenar: bool) -> Vec<String> {
    let t = if ordenar && c.json.is_some() { serde_json::from_str::<Value>(&c.texto).ok().and_then(|v| serde_json::to_string_pretty(&ordenado(&v)).ok()).unwrap_or_else(|| c.para_ler().into()) } else { c.para_ler().to_owned() };
    t.lines().map(|l| l.chars().take(2000).collect()).collect()
}

struct Escolha {
    este: Arc<Chegou>,
    lista: Vec<(String, u16, i64, f64, String)>,
}

impl Dialogo<Conduit> for Escolha {
    fn ver(&mut self, app: &mut Conduit, ctx: &Context) -> bool {
        let c = cores();
        let mut qual = None;
        let alto = (ctx.content_rect().height() - 260.).clamp(120., 420.);
        let (fechar, saiu) = Janela::nova("comparar", "Comparar com").icone(Icone::Trocar, c.marca).largura(560.).ver(ctx, |ui| {
            pecas::paragrafo(ui, "Escolha outro envio. Primeiro os do mesmo request, do mais novo para o mais velho.", normal(13.), c.suave);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), alto.min(self.lista.len() as f32 * 44.)), Sense::hover());
            let mut u = ui.new_child(UiBuilder::new().max_rect(r).layout(Layout::top_down(Align::Min)));
            pecas::linhas(&mut u, "comparar com", 44., self.lista.len(), None, |ui, i, r| {
                let (_, status, quando, ms, nome) = &self.lista[i];
                let resp = ui.interact(r, Id::unique(("comparar", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::ListItem, true, nome.as_str()));
                if resp.hovered() {
                    ui.painter().rect_filled(r.shrink2(vec2(0., 1.)), 9, c.realce);
                }
                let q = pecas::pintar_etiqueta(ui.painter(), pos2(r.left() + 10., r.center().y), None, &status.to_string(), tom_do_status(*status), 60.);
                let livre = Rect::from_min_max(pos2(q.right() + 12., r.top()), pos2(r.right() - 10., r.bottom()));
                let fim = pecas::escrever_fim(ui.painter(), livre, &format!("{}, {}", data_e_hora(*quando), tempo(*ms)), normal(12.), c.apagado);
                escrever(ui.painter(), livre.with_max_x(fim - 10.), nome, media(13.), c.texto);
                if resp.clicked() {
                    qual = Some(i);
                }
            });
            rodape(ui, |ui| Botao::novo("Cancelar").leve().ver(ui).clicked())
        });
        if let Some(i) = qual {
            match app.ws.as_ref().and_then(|w| w.historico.abrir_um(&self.lista[i].0)) {
                Some(v) => {
                    let b = Arc::new(Chegou::do_historico(&v));
                    // O mais velho fica na esquerda, para ler como antes e depois.
                    let (a, b) = if b.quando < self.este.quando { (b, self.este.clone()) } else { (self.este.clone(), b) };
                    app.por_aba(Conteudo::Comparar(Box::new(Tela { a, b, linhas: vec![], textos: Default::default(), so_mudou: false, ordenar: false, feito: false, atual: 0, ir: false })));
                }
                None => app.dizer(TomDoRecado::Aviso, "O corpo deste envio já saiu do disco."),
            }
            return false;
        }
        !(fechar || saiu)
    }
}

impl Conduit {
    pub fn comecar_a_comparar(&mut self, este: Arc<Chegou>) {
        let Some(w) = &self.ws else { return };
        let h = &w.historico;
        let request = h.lista.iter().find(|r| r.id == este.id).map(|r| r.request.clone()).unwrap_or_default();
        let mut v: Vec<_> = h.lista.iter().filter(|r| r.id != este.id && r.ok && h.tem_corpo(r)).take(400).collect();
        v.sort_by_key(|r| request.is_empty() || r.request != request);
        let lista: Vec<_> = v.into_iter().take(80).map(|r| (r.id.clone(), r.status, r.quando / 1000, r.ms as f64, if r.nome.is_empty() { endereco_curto(&r.url).to_owned() } else { r.nome.clone() })).collect();
        if lista.is_empty() {
            self.dizer(TomDoRecado::Info, "Ainda não há outro envio no histórico para comparar.");
            return;
        }
        self.mostrar(Escolha { este, lista });
    }

    pub fn ver_comparar(&mut self, ui: &mut Ui, onde: Rect, t: &mut Tela) {
        let c = cores();
        if !t.feito {
            t.textos = (linhas_de(&t.a, t.ordenar), linhas_de(&t.b, t.ordenar));
            t.linhas = diferencas(&t.textos.0, &t.textos.1);
            if t.so_mudou {
                // Três linhas em volta de cada mudança, para saber onde é.
                let perto: Vec<bool> = (0..t.linhas.len()).map(|i| t.linhas[i.saturating_sub(3)..(i + 4).min(t.linhas.len())].iter().any(|d| !d.igual)).collect();
                let mut i = 0;
                t.linhas.retain(|_| {
                    i += 1;
                    perto[i - 1]
                });
            }
            t.feito = true;
        }
        // Onde começa cada bloco de mudança.
        let blocos: Vec<usize> = (0..t.linhas.len()).filter(|i| !t.linhas[*i].igual && (*i == 0 || t.linhas[i - 1].igual)).collect();
        let mut corte = Corte(onde);
        let topo = corte.topo(46., 0.).shrink2(vec2(14., 0.));
        pecas::em_fila(ui, topo, |ui| {
            pecas::linha(ui, if blocos.is_empty() { "Os corpos são iguais".into() } else { plural(blocos.len(), "diferença", "diferenças") }, media(14.), c.texto);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                if !blocos.is_empty() {
                    if Botao::so_icone(Icone::SetaBaixo, "Próxima diferença").leve().ver(ui).clicked() {
                        t.atual = (t.atual + 1) % blocos.len();
                        t.ir = true;
                    }
                    if Botao::so_icone(Icone::SetaCima, "Diferença anterior").leve().ver(ui).clicked() {
                        t.atual = (t.atual + blocos.len() - 1) % blocos.len();
                        t.ir = true;
                    }
                }
                if Botao::novo("Só o que mudou").leve().pequeno().ativo(t.so_mudou).ver(ui).clicked() {
                    t.so_mudou = !t.so_mudou;
                    t.feito = false;
                }
                if (t.a.json.is_some() || t.b.json.is_some()) && Botao::novo("Ignorar a ordem dos campos").leve().pequeno().ativo(t.ordenar).ver(ui).clicked() {
                    t.ordenar = !t.ordenar;
                    t.feito = false;
                }
            });
        });
        let meio = onde.center().x;
        let cabeca = corte.topo(30., 0.);
        for (x, r) in [(&t.a, cabeca.with_max_x(meio)), (&t.b, cabeca.with_min_x(meio))] {
            let r = r.shrink2(vec2(14., 0.));
            let fim = escrever(ui.painter(), r, &x.status.to_string(), mono_forte(12.5), tom_do_status(x.status).texto);
            escrever(ui.painter(), r.with_min_x(fim + 10.), &format!("{}, {}, {}", if x.nome.is_empty() { endereco_curto(&x.url) } else { &x.nome }, data_e_hora(x.quando), tempo(x.ms)), normal(12.5), c.suave);
        }
        ui.painter().hline(onde.x_range(), corte.0.top(), Stroke::new(1., c.linha));
        ui.painter().vline(meio, cabeca.top()..=onde.bottom(), Stroke::new(1., c.linha));
        if t.linhas.is_empty() {
            pecas::dentro(ui, corte.0, |ui| vazio(ui, Icone::Certo, "Nada diferente", "Os dois corpos são iguais, linha por linha.", |_| {}));
            return;
        }
        let alvo = std::mem::take(&mut t.ir).then(|| blocos.get(t.atual).map(|b| b + 6)).flatten().map(|b| b.min(t.linhas.len() - 1));
        let margem = (t.textos.0.len().max(t.textos.1.len()).max(100).ilog10() + 1) as f32 * 7. + 18.;
        let atual = blocos.get(t.atual).copied();
        let mut u = ui.new_child(UiBuilder::new().max_rect(corte.0).layout(Layout::top_down(Align::Min)));
        u.set_clip_rect(ui.clip_rect().intersect(corte.0));
        pecas::linhas(&mut u, "comparacao", 19., t.linhas.len(), alvo, |ui, i, r| {
            let d = t.linhas[i];
            let lado = |ui: &Ui, r: Rect, n: Option<usize>, textos: &[String], tom: Tom| {
                let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(r));
                if !d.igual {
                    p.rect_filled(r, 0, if n.is_some() { tom.fundo } else { com_alfa(c.realce, 0.5) });
                }
                if let Some(n) = n {
                    p.text(pos2(r.left() + margem - 8., r.center().y), egui::Align2::RIGHT_CENTER, n + 1, mono(11.), c.apagado);
                    p.text(pos2(r.left() + margem + 4., r.center().y), egui::Align2::LEFT_CENTER, &textos[n], mono(12.), if d.igual { c.suave } else { c.texto });
                }
            };
            lado(ui, r.with_max_x(meio), d.a, &t.textos.0, c.ruim);
            lado(ui, r.with_min_x(meio + 1.), d.b, &t.textos.1, c.bom);
            if atual == Some(i) {
                ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(3., r.height())), 0, c.destaque);
            }
        });
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn d(a: &str, b: &str) -> String {
        let v = |t: &str| t.chars().map(String::from).collect::<Vec<_>>();
        let (a, b) = (v(a), v(b));
        diferencas(&a, &b).iter().map(|x| match (x.a, x.b) { (Some(i), Some(j)) if x.igual => { assert_eq!(a[i], b[j]); "=" } (Some(_), Some(_)) => "~", (Some(_), None) => "-", _ => "+" }).collect()
    }

    #[test]
    fn acha_o_caminho_mais_curto() {
        assert_eq!(d("abc", "abc"), "===");
        assert_eq!(d("", ""), "");
        assert_eq!(d("", "ab"), "++");
        assert_eq!(d("ab", ""), "--");
        assert_eq!(d("abcd", "abxd"), "==~=");
        assert_eq!(d("abcd", "acd"), "=-==");
        assert_eq!(d("acd", "abbcd"), "=++==");
        assert_eq!(d("xaby", "abz"), "-==~");
    }

    #[test]
    fn as_linhas_sempre_batem() {
        // Muitas combinações pequenas: nada se perde, e a ordem se mantém.
        let letras = |mut n: usize, t: usize| (0..t).map(|_| { let c = ["a", "b", "c"][n % 3]; n /= 3; c.to_owned() }).collect::<Vec<_>>();
        for x in 0..81 {
            for y in 0..81 {
                let (a, b) = (letras(x, 4), letras(y, 4));
                let s = diferencas(&a, &b);
                assert_eq!(s.iter().filter_map(|l| l.a).collect::<Vec<_>>(), [0, 1, 2, 3]);
                assert_eq!(s.iter().filter_map(|l| l.b).collect::<Vec<_>>(), [0, 1, 2, 3]);
                assert!(s.iter().filter(|l| l.igual).all(|l| a[l.a.unwrap()] == b[l.b.unwrap()]));
            }
        }
    }
}
