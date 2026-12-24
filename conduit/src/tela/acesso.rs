//! A autenticação de um request ou de uma pasta.
use super::{
    escrita::{Escrita, Sabe, rotulo},
};
use crate::nucleo::modelo::{Auth, TipoDeAuth};
use base::{
    icones::Icone,
    pecas::{self, Item, seletor},
    tema::{cores, normal},
};
use egui::{Id, Rect, ScrollArea, Ui, vec2};

/// Um segredo escrito direto no arquivo, em vez de numa variável do cofre.
pub fn em_texto_puro(a: &Auth) -> Vec<(&'static str, &'static str)> {
    let campos: &[(&str, &str)] = match a.tipo() {
        TipoDeAuth::Bearer => &[("token", "token")],
        TipoDeAuth::Basic => &[("password", "senha")],
        TipoDeAuth::Chave => &[("value", "chave")],
        TipoDeAuth::OAuth2 => &[("clientSecret", "client_secret"), ("password", "senha")],
        _ => &[],
    };
    campos.iter().copied().filter(|(c, _)| { let v = a.campo(c); !v.trim().is_empty() && !v.contains("{{") }).collect()
}

pub struct Tela<'a> {
    pub sabe: &'a Sabe,
    /// Quem dá a auth quando esta é herdada, e o que ela faz.
    pub herdada: Option<(String, String)>,
    /// O que o usuário pediu para guardar no cofre.
    pub guardar: Option<Vec<(&'static str, &'static str)>>,
    pub abrir_dono: bool,
    /// Numa pasta, herdar quer dizer da pasta de cima.
    pub grupo: bool,
}

fn explicacao(t: TipoDeAuth, grupo: bool) -> &'static str {
    match t {
        TipoDeAuth::Herdar if grupo => "Usa a de quem estiver acima. Os requests daqui também.",
        TipoDeAuth::Herdar => "Usa a que estiver na pasta ou na collection.",
        TipoDeAuth::Nenhuma => "Nada vai junto, mesmo que a pasta tenha uma.",
        TipoDeAuth::Bearer => "Vai no header Authorization, com Bearer na frente.",
        TipoDeAuth::Basic => "Usuário e senha juntos, em base64, no header Authorization.",
        TipoDeAuth::Chave => "Uma chave com o nome que a API pedir.",
        TipoDeAuth::OAuth2 => "Pede o token sozinho, guarda no cofre e renova quando vence.",
    }
}

impl Tela<'_> {
    pub fn ver(&mut self, ui: &mut Ui, id: Id, onde: Rect, a: &mut Auth) -> bool {
        let antes = a.clone();
        pecas::dentro(ui, onde.shrink2(vec2(16., 0.)), |ui| {
            ScrollArea::vertical().id_salt(id.with("acesso")).auto_shrink(false).max_height(onde.height()).min_scrolled_height(onde.height()).show(ui, |ui| {
                ui.add_space(12.);
                ui.set_max_width(ui.available_width().min(620.));
                ui.spacing_mut().item_spacing.y = 6.;
                self.dentro(ui, id, a);
                ui.add_space(16.);
            });
        });
        *a != antes
    }

    fn campo(&self, ui: &mut Ui, id: Id, a: &mut Auth, campo: &str, nome: &str, dica: &str, senha: bool) {
        rotulo(ui, nome);
        let mut t = a.campo(campo);
        let eu = id.with(("campo", campo));
        let foco = ui.memory(|m| m.has_focus(eu));
        if Escrita::nova(&mut t, dica, self.sabe).nome(nome).senha(senha && !foco).em_campo(ui, eu, f32::INFINITY).mudou {
            a.por(campo, &t);
        }
    }

    fn escolha(ui: &mut Ui, a: &mut Auth, campo: &str, nome: &str, opcoes: &[(&str, &str)]) {
        rotulo(ui, nome);
        let v = a.campo(campo);
        let atual = opcoes.iter().find(|(c, _)| *c == v).unwrap_or(&opcoes[0]);
        let novo = seletor(ui, campo, None, atual.1, 260., |m| opcoes.iter().find(|(c, n)| m.com(Item::novo(None, *n).marcado(*c == atual.0))).map(|(c, _)| (*c).to_owned())).flatten();
        if let Some(n) = novo {
            a.por(campo, &n);
        }
    }

    fn dentro(&mut self, ui: &mut Ui, id: Id, a: &mut Auth) {
        let c = cores();
        let tipo = a.tipo();
        let novo = seletor(ui, "tipo", Some(Icone::Chave), tipo.nome(), 260., |m| TipoDeAuth::TODOS.into_iter().find(|t| m.com(Item::novo(None, t.nome()).marcado(*t == tipo)))).flatten();
        if let Some(t) = novo {
            a.trocar(t);
        }
        pecas::paragrafo(ui, explicacao(tipo, self.grupo), normal(12.5), c.suave);
        if tipo == TipoDeAuth::Herdar {
            ui.add_space(6.);
            match &self.herdada {
                Some((de, o_que)) => pecas::faixa(ui, c.info, Icone::FlechaCima, &format!("Vem de {de}: {o_que}"), |ui| {
                    if pecas::Botao::novo("Abrir").leve().pequeno().ver(ui).clicked() {
                        self.abrir_dono = true;
                    }
                }),
                None => pecas::faixa(ui, c.neutro, Icone::Info, "Ninguém acima tem autenticação, então nada vai junto.", |_| {}),
            }
            return;
        }
        let puro = em_texto_puro(a);
        if !puro.is_empty() {
            ui.add_space(4.);
            let t = if puro.len() == 1 { "Este segredo está escrito no arquivo do request, e vai junto se a pasta for para o Git." } else { "Estes segredos estão escritos no arquivo do request, e vão junto se a pasta for para o Git." };
            pecas::faixa(ui, c.aviso, Icone::Alerta, t, |ui| {
                if pecas::Botao::novo("Guardar no cofre").icone(Icone::Cadeado).pequeno().ver(ui).clicked() {
                    self.guardar = Some(puro);
                }
            });
        }
        match tipo {
            TipoDeAuth::Bearer => self.campo(ui, id, a, "token", "Token", "{{token}}", true),
            TipoDeAuth::Basic => {
                self.campo(ui, id, a, "username", "Usuário", "", false);
                self.campo(ui, id, a, "password", "Senha", "{{senha}}", true);
            }
            TipoDeAuth::Chave => {
                self.campo(ui, id, a, "key", "Nome", "X-Api-Key", false);
                self.campo(ui, id, a, "value", "Valor", "{{chave}}", true);
                Self::escolha(ui, a, "in", "Onde vai", &[("header", "Header"), ("query", "Query, na url"), ("cookie", "Cookie")]);
            }
            TipoDeAuth::OAuth2 => {
                Self::escolha(ui, a, "grant", "Como pedir", &[("client_credentials", "Credenciais do cliente"), ("password", "Usuário e senha")]);
                self.campo(ui, id, a, "tokenUrl", "Endereço do token", "https://servidor/oauth/token", false);
                self.campo(ui, id, a, "clientId", "Client id", "", false);
                self.campo(ui, id, a, "clientSecret", "Client secret", "{{client_secret}}", true);
                if a.campo("grant") == "password" {
                    self.campo(ui, id, a, "username", "Usuário", "", false);
                    self.campo(ui, id, a, "password", "Senha", "{{senha}}", true);
                }
                self.campo(ui, id, a, "scope", "Escopo", "opcional", false);
                self.campo(ui, id, a, "audience", "Audience", "opcional", false);
                Self::escolha(ui, a, "clientAuth", "Onde vão as credenciais", &[("body", "No corpo"), ("header", "No header, como Basic")]);
                self.campo(ui, id, a, "prefix", "Palavra antes do token", "Bearer", false);
            }
            _ => {}
        }
    }
}
