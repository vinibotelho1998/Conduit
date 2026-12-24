//! O envio: monta fora da janela, acompanha enquanto acontece e guarda o que voltou. Também a aba
//! de um envio que está no histórico.
use super::{
    Conduit, Pedido,
    abas::Conteudo,
    chegou::Chegou,
    escrita::Sabe,
    registro,
    resposta::{Feito, Quadro},
};
use crate::nucleo::{
    cofre::{Cofre, Segredos},
    cookies::Cookies,
    envio::{self, Certificados, Contexto},
    historico,
    http::{Evento, Fase, header},
    modelo::{Arvore, Conta, Request},
    rede::Proxy,
};
use base::{
    icones::Icone,
    moldura::{ComMoldura, Pedir},
    pecas::{self, Botao, Corte, TomDoRecado, escrever},
    processo::Parar,
    tema::{cores, forte, mono, mono_forte, normal},
    texto::{data_e_hora, faz},
};
use egui::{Id, Rect, Ui, vec2};
use serde_json::Value;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Instant,
};

/// O que se sabe de um envio enquanto ele acontece.
#[derive(Default)]
pub struct Vivo {
    pub fase: Fase,
    pub enviado: (u64, u64),
    pub status: u16,
    pub texto: bool,
    pub recebido: u64,
    pub esperado: u64,
    /// O fim do que já chegou, para mostrar ao vivo.
    pub dados: Vec<u8>,
}

pub struct Andamento {
    pub parar: Parar,
    pub inicio: Instant,
    pub vivo: Arc<Mutex<Vivo>>,
}

const TETO_AO_VIVO: usize = 48 * 1024;

impl Vivo {
    pub fn contar(&mut self, e: Evento) {
        match e {
            Evento::Fase(f) => self.fase = f,
            Evento::Enviado(a, b) => self.enviado = (a, b),
            Evento::Cabeca(p) => {
                self.status = p.status;
                let tipo = header(&p.headers, "content-type").unwrap_or_default().to_lowercase();
                self.texto = tipo.starts_with("text/") || tipo.contains("json") || tipo.contains("xml") || tipo.contains("event-stream");
                // Com compressão, o tamanho anunciado não é o que se conta aqui.
                self.esperado = if header(&p.headers, "content-encoding").is_some() { 0 } else { header(&p.headers, "content-length").and_then(|v| v.trim().parse().ok()).unwrap_or(0) };
                (self.recebido, self.dados) = (0, vec![]);
            }
            Evento::Dados(b) => {
                self.recebido += b.len() as u64;
                self.dados.extend_from_slice(b);
                if self.dados.len() > TETO_AO_VIVO * 2 {
                    self.dados.drain(..self.dados.len() - TETO_AO_VIVO);
                }
            }
        }
    }
}

/// Tudo de que um envio precisa, para rodar longe da janela.
pub struct Trabalho {
    pub request: Request,
    pub id: String,
    pub nome: String,
    pub ambiente: String,
    pub arvore: Arc<Arvore>,
    pub sabe: Sabe,
    pub cofre: Cofre,
    pub cookies: Cookies,
    pub raiz: PathBuf,
    pub proxy: Proxy,
}

pub struct Entregue {
    pub chegou: Arc<Chegou>,
    pub linha: Value,
    pub guardar: Vec<(String, String)>,
    pub antes: Cookies,
    pub depois: Cookies,
}

pub enum Fim {
    Faltam(Vec<String>),
    Feito(Box<Entregue>),
}

impl Trabalho {
    pub fn preparar(&self, esconder: bool) -> envio::Preparado {
        let segredos: Segredos = self.cofre.ler().unwrap_or_default();
        let linhagem = self.arvore.linhagem(&self.id);
        envio::preparar(&self.request, &Contexto { raiz: &self.raiz, linhagem: &linhagem, variaveis: &self.sabe.0, certificados: Certificados::do_workspace(&self.arvore, &self.raiz, &segredos), segredos: &segredos, cookies: self.cookies.clone(), proxy: self.proxy.clone(), esconder })
    }

    pub fn rodar(self, assim_mesmo: bool, parar: &Parar, ver: &mut dyn FnMut(Evento)) -> Fim {
        let p = self.preparar(false);
        if !p.faltam.is_empty() && !assim_mesmo {
            return Fim::Faltam(p.faltam);
        }
        let r = envio::enviar(p.clone(), &self.cofre, parar, ver);
        let id = historico::novo_id();
        let caminho = self.arvore.caminho(&self.id);
        let linha = historico::linha(&id, &self.request, (&self.id, &caminho, &self.nome), &self.ambiente, &p, &r);
        let guardar = r.conferidas.iter().filter(|c| c.regra.conta == Conta::Guardar && c.certo).filter_map(|c| Some((c.regra.alvo.trim().to_owned(), c.achado.clone()?))).collect();
        let depois = r.resposta.as_ref().map_or_else(|f| f.cookies.clone(), |x| x.cookies.clone());
        Fim::Feito(Box::new(Entregue { chegou: Arc::new(Chegou::de_resultado(&id, &self.nome, &p, r)), linha, guardar, antes: self.cookies, depois }))
    }
}

/// Põe no guardado só o que este envio mudou, porque outro pode ter terminado no meio.
fn fundir(tem: &mut Cookies, antes: &Cookies, depois: &Cookies) -> bool {
    let mut mudou = false;
    for (host, nomes) in &depois.0 {
        for (n, v) in nomes {
            if antes.0.get(host).and_then(|m| m.get(n)) != Some(v) {
                tem.0.entry(host.clone()).or_default().insert(n.clone(), v.clone());
                mudou = true;
            }
        }
    }
    for (host, nomes) in &antes.0 {
        for n in nomes.keys().filter(|n| !depois.0.get(host).is_some_and(|m| m.contains_key(*n))) {
            mudou |= tem.0.get_mut(host).is_some_and(|m| m.remove(n).is_some());
        }
    }
    tem.0.retain(|_, m| !m.is_empty());
    mudou
}

impl Conduit {
    pub fn trabalho(&mut self, id: &str, nome: &str, request: &Request) -> Option<Trabalho> {
        let sabe = self.sabe(id);
        let proxy = self.ajustes.proxy();
        let cofre = self.ws.as_ref()?.cofre(&self.conta);
        let w = self.ws.as_ref()?;
        Some(Trabalho { request: request.clone(), id: id.into(), nome: nome.into(), ambiente: w.arvore.ambiente().map(|a| a.nome.clone()).unwrap_or_default(), arvore: w.arvore.clone(), sabe, cofre, cookies: w.cookies.clone(), raiz: w.w.pasta.clone(), proxy })
    }

    pub fn enviar(&mut self, chave: u64, assim_mesmo: bool) {
        let assim_mesmo = assim_mesmo || self.ajustes.enviar_sem_valor;
        let Some(e) = self.editor_de(chave) else { return };
        if e.envio.is_some() {
            return;
        }
        e.faltam.clear();
        if e.request.url.trim().is_empty() {
            e.focar_url = true;
            self.dizer(TomDoRecado::Aviso, "Falta o endereço.");
            return;
        }
        let (id, nome, request, solto, sujo) = (e.id.clone(), e.nome.clone(), e.request.clone(), e.solto, e.sujo);
        if self.ajustes.salvar_sozinho && sujo && !solto {
            self.salvar(chave);
        }
        let Some(t) = self.trabalho(&id, &nome, &request) else { return };
        let (parar, vivo) = (Parar::default(), Arc::new(Mutex::new(Vivo::default())));
        if let Some(e) = self.editor_de(chave) {
            e.envio = Some(Andamento { parar: parar.clone(), inicio: Instant::now(), vivo: vivo.clone() });
        }
        let ctx = self.ctx.clone();
        let ws = self.ws.as_ref().map(|w| w.w.id.clone());
        self.tarefas.fazer(
            move || {
                t.rodar(assim_mesmo, &parar, &mut |e| {
                    vivo.lock().unwrap().contar(e);
                    ctx.request_repaint_after(std::time::Duration::from_millis(30));
                })
            },
            move |a, fim| {
                if a.ws.as_ref().map(|w| w.w.id.clone()) == ws {
                    a.terminou(chave, fim);
                }
            },
        );
    }

    fn terminou(&mut self, chave: u64, fim: Fim) {
        let durou = self.editor_de(chave).and_then(|e| e.envio.take()).map(|x| x.inicio.elapsed());
        match fim {
            Fim::Faltam(f) => {
                if let Some(e) = self.editor_de(chave) {
                    e.faltam = f;
                }
            }
            Fim::Feito(f) => {
                self.receber(&f);
                if let Some(e) = self.editor_de(chave) {
                    e.quadro.trocar(f.chegou.clone());
                }
                if self.ajustes.avisar && durou.is_some_and(|d| d.as_secs() >= 4) && !self.ctx.input(|i| i.focused) {
                    base::sistema::avisar(&f.chegou.nome, &f.chegou.resumo(), "");
                }
            }
        }
    }

    /// Histórico, cookies e variáveis de um envio que terminou.
    pub fn receber(&mut self, f: &Entregue) {
        let mut problema = None;
        if let Some(w) = &mut self.ws {
            if let Err(e) = w.historico.anotar(&f.linha) {
                problema = Some(format!("{e:#}"));
            }
            if fundir(&mut w.cookies, &f.antes, &f.depois)
                && let Err(e) = w.cookies.gravar(&w.w.pasta)
            {
                problema = Some(format!("{e:#}"));
            }
        }
        for (k, v) in &f.guardar {
            self.por_na_execucao(k, v);
        }
        self.console.anotar(registro::Item::de(&f.chegou));
        self.historico.mudou = true;
        self.lateral.mudou = true;
        if let Some(p) = problema {
            self.dizer_erro("Não consegui guardar no histórico", &p);
        }
    }

    /// Pede o valor e grava no ambiente em uso, ou nas globais.
    pub fn definir_variavel(&mut self, nome: &str, enviar: Option<u64>) {
        let onde = self.arvore().ambiente().map(|a| (a.id.clone(), a.nome.clone()));
        let texto = match &onde {
            Some((_, n)) => format!("O valor vai para o ambiente {n}."),
            None => "Nenhum ambiente está em uso, então o valor vai para as globais.".into(),
        };
        let nome = nome.to_owned();
        self.mostrar(Pedir::novo(format!("Valor de {nome}"), "Valor", if enviar.is_some() { "Salvar e enviar" } else { "Salvar" }).texto(texto).caixa("É secreta, guardar no cofre", false).pronto(move |a: &mut Self, v, secreta| {
            a.mudar(|t| {
                let l = match &onde {
                    Some((id, _)) => match t.ambientes.iter_mut().find(|e| e.id == *id) {
                        Some(e) => &mut e.valores,
                        None => &mut t.globais,
                    },
                    None => &mut t.globais,
                };
                match l.iter_mut().find(|x| x.chave == nome) {
                    Some(x) => (x.valor, x.ligada, x.secreta) = (v, true, x.secreta || secreta),
                    None => l.push(crate::nucleo::modelo::Linha { secreta, ..crate::nucleo::modelo::Linha::nova(nome.clone(), v) }),
                }
            });
            if let Some(c) = enviar {
                a.enviar(c, false);
            }
        }));
    }

    // ---- um envio do histórico ----

    pub fn abrir_envio(&mut self, id: &str) {
        if let Some(c) = self.abas.iter().find(|a| matches!(&a.c, Conteudo::Envio(e) if e.id == id)).map(|a| a.chave) {
            self.atual = c;
            return;
        }
        let Some(v) = self.ws.as_ref().and_then(|w| w.historico.abrir_um(id)) else {
            self.dizer(TomDoRecado::Aviso, "Este envio não está mais no histórico.");
            return;
        };
        // Um envio olhado toma o lugar do anterior, para o histórico não encher a tira de abas.
        let t = Box::new(Tela::nova(v));
        if let Some(a) = self.abas.iter_mut().find(|a| matches!(a.c, Conteudo::Envio(_))) {
            a.c = Conteudo::Envio(t);
            self.atual = a.chave;
        } else {
            self.por_aba(Conteudo::Envio(t));
        }
    }

    pub fn ver_envio(&mut self, ui: &mut Ui, onde: Rect, e: &mut Tela) {
        let c = cores();
        let mut corte = Corte(onde);
        let topo = corte.topo(76., 0.).shrink2(vec2(16., 8.));
        let (chegou, request) = (e.quadro.chegou.clone().unwrap_or_default(), e.request.clone());
        pecas::do_fim(ui, topo, |ui| {
            let existe = self.no(&request).is_some();
            if Botao::novo("Abrir como novo request").icone(Icone::Mais).ver(ui).clicked() {
                let (r, nome) = (historico::para_request(&e.valor), e.nome.clone());
                self.logo(move |a| { let _ = a.abrir_solto(&nome, r); });
            }
            if existe && Botao::novo("Ir para o request").leve().ver(ui).clicked() {
                self.logo(move |a| a.abrir_request(&request));
            }
            let r = ui.available_rect_before_wrap();
            let l = |i: f32| Rect::from_min_size(r.min + vec2(0., i * 20.), vec2(r.width() - 8., 20.));
            escrever(ui.painter(), l(0.), if e.nome.is_empty() { "Request solto" } else { &e.nome }, forte(15.), c.texto);
            let fim = escrever(ui.painter(), l(1.), &chegou.metodo, mono_forte(12.), super::abas::cor_do_metodo(&chegou.metodo));
            escrever(ui.painter(), l(1.).with_min_x(fim + 8.), &chegou.url, mono(12.), c.suave);
            let amb = e.valor["env"].as_str().unwrap_or_default();
            escrever(ui.painter(), l(2.), &format!("{}, {}{}", data_e_hora(chegou.quando), faz(chegou.quando), if amb.is_empty() { String::new() } else { format!(", ambiente {amb}") }), normal(12.), c.apagado);
        });
        ui.painter().hline(corte.0.x_range(), corte.0.top(), egui::Stroke::new(1., c.linha));
        let feitos = e.quadro.ver(ui, Id::unique(("envio", &e.id)), corte.0, &mut self.ajustes.quebrar, false);
        for f in feitos {
            match f {
                Feito::Cookies => self.pedir(Pedido::Cookies),
                f => self.fazer_do_quadro(&chegou, f),
            }
        }
    }
}

pub struct Tela {
    pub id: String,
    pub nome: String,
    pub metodo: String,
    request: String,
    valor: Value,
    pub quadro: Quadro,
}

impl Tela {
    pub fn nova(valor: Value) -> Self {
        let t = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let mut quadro = Quadro::default();
        quadro.trocar(Arc::new(Chegou::do_historico(&valor)));
        Self { id: t(&valor["id"]), nome: t(&valor["name"]), metodo: t(&valor["request"]["method"]), request: t(&valor["requestId"]), valor, quadro }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn dois_envios_juntos_nao_perdem_cookie() {
        let c = |v: &[(&str, &str)]| Cookies([("h".to_owned(), v.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect())].into());
        let antes = c(&[("a", "1"), ("velho", "x")]);
        let mut tem = antes.clone();
        assert!(fundir(&mut tem, &antes, &c(&[("a", "2"), ("velho", "x")])));
        assert!(fundir(&mut tem, &antes, &c(&[("a", "1"), ("b", "3")])));
        assert_eq!(tem, c(&[("a", "2"), ("b", "3")]));
        assert!(!fundir(&mut tem, &antes, &antes));
    }
}
