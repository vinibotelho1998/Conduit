//! Autenticação: de quem o request herda, o que cada tipo manda e o token do OAuth2.
use super::{
    cofre::Segredos,
    envio::Certificados,
    http::{self, Parte, Pedido},
    modelo::{Auth, No, Request, TipoDeAuth, codificar_pares},
    rede::Proxy,
    variaveis::{Troca, esconder},
};
use anyhow::{Result, anyhow, bail, ensure};
use base::processo::Parar;
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::digest;
use serde_json::{Value, json};
use std::time::Duration;

/// Margem antes de o token vencer, para ele não vencer no caminho.
const FOLGA: f64 = 30.;
/// O que aparece no lugar do token enquanto ele não foi pedido.
pub const MARCA_DO_TOKEN: &str = "{{oauth2_token}}";

#[derive(Clone, Debug, Default)]
pub struct Aplicada {
    pub tipo: TipoDeAuth,
    /// De onde veio, para dizer na tela.
    pub origem: String,
    pub headers: Vec<(String, String)>,
    pub params: Vec<(String, String)>,
    pub cookies: Vec<(String, String)>,
    pub detalhe: String,
    pub erro: Option<String>,
    pub token: Option<PedidoDeToken>,
}

/// A auth que vale e de quem ela é: do próprio request, ou da pasta mais próxima que define uma.
pub fn efetiva<'a>(r: &'a Request, linhagem: &[&'a No]) -> (Option<&'a Auth>, String) {
    if r.auth.tipo() != TipoDeAuth::Herdar {
        return (Some(&r.auth), "deste request".into());
    }
    herdada(linhagem)
}

/// O que chega de cima para quem herda.
pub fn herdada<'a>(linhagem: &[&'a No]) -> (Option<&'a Auth>, String) {
    for (i, n) in linhagem.iter().enumerate().rev() {
        if let Some(g) = n.como_grupo().filter(|g| g.auth.tipo() != TipoDeAuth::Herdar) {
            return (Some(&g.auth), format!("{} {}", if i == 0 { "da collection" } else { "da pasta" }, n.nome));
        }
    }
    (None, String::new())
}

/// Monta o que a auth acrescenta. Não vai à rede: um token que falta fica para a hora do envio.
pub fn aplicar(auth: &Auth, t: &mut Troca, guardados: &Segredos) -> Aplicada {
    let tipo = auth.tipo();
    let mut a = Aplicada { tipo, ..Default::default() };
    let campo = |t: &mut Troca, n: &str| t.em(&auth.campo(n));
    // O valor final também entra na lista de segredos: o base64 do Basic não contém o texto da
    // senha, e sem isso ele apareceria no histórico.
    match tipo {
        TipoDeAuth::Herdar | TipoDeAuth::Nenhuma => {}
        TipoDeAuth::Bearer => {
            let token = campo(t, "token");
            if token.trim().is_empty() {
                a.erro = Some("Falta o token do Bearer.".into());
                return a;
            }
            a.detalhe = "Authorization: Bearer".into();
            a.headers.push(("Authorization".into(), format!("Bearer {}", token.trim())));
            t.guardar_segredo("auth.bearer", token.trim());
        }
        TipoDeAuth::Basic => {
            let (usuario, senha) = (campo(t, "username"), campo(t, "password"));
            let junto = STANDARD.encode(format!("{usuario}:{senha}"));
            a.detalhe = format!("Authorization: Basic, usuário {}", if usuario.is_empty() { "vazio" } else { &usuario });
            a.headers.push(("Authorization".into(), format!("Basic {junto}")));
            t.guardar_segredo("auth.password", &senha);
            t.guardar_segredo("auth.basic", &junto);
        }
        TipoDeAuth::Chave => {
            let (nome, valor) = (campo(t, "key"), campo(t, "value"));
            if nome.trim().is_empty() {
                a.erro = Some("Falta o nome da chave de API.".into());
                return a;
            }
            let (onde, lista) = match auth.campo("in").as_str() {
                "query" => ("query", &mut a.params),
                "cookie" => ("cookie", &mut a.cookies),
                _ => ("header", &mut a.headers),
            };
            a.detalhe = format!("{onde} {nome}");
            lista.push((nome.trim().into(), valor.clone()));
            t.guardar_segredo("auth.apikey", &valor);
        }
        TipoDeAuth::OAuth2 => {
            let ou = |v: String, p: &str| if v.is_empty() { p.to_owned() } else { v };
            let p = PedidoDeToken {
                url: campo(t, "tokenUrl").trim().into(),
                cliente: campo(t, "clientId"),
                segredo: campo(t, "clientSecret"),
                escopo: campo(t, "scope"),
                publico: campo(t, "audience"),
                concessao: ou(auth.campo("grant"), "client_credentials"),
                usuario: campo(t, "username"),
                senha: campo(t, "password"),
                no_header: auth.campo("clientAuth") == "header",
                prefixo: ou(auth.campo("prefix"), "Bearer"),
            };
            if p.url.is_empty() || p.cliente.is_empty() {
                a.erro = Some("O OAuth2 precisa do endereço do token e do client id.".into());
                return a;
            }
            t.guardar_segredo("auth.clientSecret", &p.segredo);
            t.guardar_segredo("auth.password", &p.senha);
            match p.guardado(guardados).filter(|_| !t.esconder) {
                Some((token, falta)) => {
                    a.detalhe = format!("Token guardado, vale mais {}", tempo(falta));
                    a.headers.push(("Authorization".into(), format!("{} {token}", p.prefixo)));
                    t.guardar_segredo("auth.oauth2", &token);
                }
                None => {
                    a.detalhe = "O token é pedido na hora do envio".into();
                    a.headers.push(("Authorization".into(), format!("{} {MARCA_DO_TOKEN}", p.prefixo)));
                }
            }
            a.token = Some(p);
        }
    }
    a
}

fn tempo(s: f64) -> String {
    let s = s as i64;
    if s >= 5400 { format!("{} h", (s + 1800) / 3600) } else if s >= 90 { format!("{} min", (s + 30) / 60) } else { format!("{s} s") }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PedidoDeToken {
    pub url: String,
    pub cliente: String,
    pub segredo: String,
    pub escopo: String,
    pub publico: String,
    pub concessao: String,
    pub usuario: String,
    pub senha: String,
    /// Manda o client id e o segredo no header, em vez de no corpo.
    pub no_header: bool,
    pub prefixo: String,
}

impl PedidoDeToken {
    /// Onde o token mora no cofre. Muda se a credencial mudar, e é a mesma conta do Conduit 1.
    pub fn chave(&self) -> String {
        let mut v = vec![self.url.clone(), self.cliente.clone(), self.escopo.clone(), self.publico.clone(), self.concessao.clone()];
        let hex = |t: &str| digest::digest(&digest::SHA256, t.as_bytes()).as_ref().iter().map(|b| format!("{b:02x}")).collect::<String>();
        if !self.segredo.is_empty() {
            v.push(hex(&self.segredo));
        }
        if !self.usuario.is_empty() {
            v.push(self.usuario.clone());
        }
        let ascii = |t: &str| Value::from(t).to_string().chars().map(|c| if c.is_ascii() { c.to_string() } else { c.encode_utf16(&mut [0; 2]).iter().map(|u| format!("\\u{u:04x}")).collect() }).collect::<String>();
        format!("oauth:{}", &hex(&format!("[{}]", v.iter().map(|t| ascii(t)).collect::<Vec<_>>().join(", ")))[..24])
    }

    /// O token do cofre, se ainda vale, e quantos segundos faltam.
    pub fn guardado(&self, cofre: &Segredos) -> Option<(String, f64)> {
        let v: Value = serde_json::from_str(cofre.get(&self.chave())?).ok()?;
        let token = v["token"].as_str().filter(|t| !t.is_empty())?;
        let falta = v["expira"].as_f64()? - agora();
        (falta > FOLGA).then(|| (token.to_owned(), falta))
    }

    /// Pede um token novo. Devolve o token e o que guardar no cofre.
    pub fn pedir(&self, proxy: &Proxy, certificados: &Certificados, parar: &Parar) -> Result<(String, Option<String>, String)> {
        let mut campos = vec![("grant_type", self.concessao.as_str())];
        let mut headers = vec![("Content-Type".to_owned(), "application/x-www-form-urlencoded".to_owned()), ("Accept".to_owned(), "application/json".to_owned())];
        if self.no_header {
            let c = |t: &str| super::modelo::codificar(t);
            headers.push(("Authorization".into(), format!("Basic {}", STANDARD.encode(format!("{}:{}", c(&self.cliente), c(&self.segredo))))));
        } else {
            campos.push(("client_id", &self.cliente));
            campos.push(("client_secret", &self.segredo));
        }
        campos.extend([("username", self.usuario.as_str()), ("password", &self.senha), ("scope", &self.escopo), ("audience", &self.publico)]);
        campos.retain(|(_, v)| !v.is_empty());
        let p = Pedido {
            metodo: "POST".into(),
            url: self.url.clone(),
            headers,
            corpo: vec![Parte::Bytes(codificar_pares(campos).into_bytes())],
            limite: Some(Duration::from_secs(30)),
            conferir: true,
            // Um 307 mandaria o segredo para outro endereço.
            seguir: false,
            proxy: proxy.clone(),
            certificados: certificados.clone(),
            ..Default::default()
        };
        let limpo = |t: &str| esconder(t, &[("client_secret".into(), self.segredo.clone()), ("senha".into(), self.senha.clone())]);
        let r = http::enviar(&p, parar, &mut |_| {}).map_err(|f| if f.parado { anyhow!(super::rede::Parado) } else { anyhow!("Não consegui pedir o token. {}", limpo(&f.motivo)) })?;
        let (status, texto) = (r.ultimo().status, http::texto(&r.corpo, r.header("content-type").unwrap_or_default()));
        ensure!(!(300..400).contains(&status), "O servidor do token redirecionou, com status {status}. Use o endereço final dele.");
        let v: Value = serde_json::from_str(&texto).unwrap_or_default();
        if status >= 400 {
            let dito = v["error_description"].as_str().or(v["error"].as_str()).map_or_else(|| texto.chars().take(200).collect(), str::to_owned);
            bail!("O servidor do token respondeu {status}: {}", limpo(&dito));
        }
        let token = v["access_token"].as_str().map(str::trim).filter(|t| !t.is_empty()).ok_or_else(|| anyhow!("A resposta do servidor do token não trouxe access_token."))?;
        let vida = v["expires_in"].as_f64().or_else(|| v["expires_in"].as_str()?.trim().parse().ok()).filter(|n| n.is_finite()).unwrap_or(3600.).floor();
        let guardar = (vida > 0.).then(|| json!({"token": token, "expira": agora() + vida}).to_string());
        Ok((token.to_owned(), guardar, format!("Token novo, vale {}", tempo(vida))))
    }
}

fn agora() -> f64 {
    super::modelo::agora_ms() as f64 / 1000.
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::nucleo::variaveis::Variaveis;

    #[test]
    fn cada_tipo_manda_o_seu() {
        let v = Variaveis::new();
        let aplicar = |tipo, campos: &[(&str, &str)]| {
            let mut t = Troca::nova(&v);
            let a = aplicar(&Auth::nova(tipo, campos), &mut t, &Segredos::new());
            (a, t.segredos)
        };
        let (a, s) = aplicar(TipoDeAuth::Basic, &[("username", "u"), ("password", "é")]);
        assert_eq!(a.headers[0].1, "Basic dTrDqQ==");
        assert_eq!(s.len(), 2);
        assert_eq!(aplicar(TipoDeAuth::Chave, &[("key", "k"), ("value", "v"), ("in", "query")]).0.params, [("k".to_owned(), "v".to_owned())]);
        assert!(aplicar(TipoDeAuth::Bearer, &[]).0.erro.is_some() && aplicar(TipoDeAuth::OAuth2, &[("tokenUrl", "x")]).0.erro.is_some());
        let (a, _) = aplicar(TipoDeAuth::OAuth2, &[("tokenUrl", "http://a/t"), ("clientId", "c")]);
        assert_eq!(a.headers[0].1, "Bearer {{oauth2_token}}");
    }

    #[test]
    fn token_do_cofre_do_conduit_1() {
        // Conta feita pelo auth.py: _assinatura com url, client id, escopo, audience e segredo.
        let p = PedidoDeToken { url: "http://a/tókên".into(), cliente: "cli".into(), escopo: "ler \"x\"".into(), publico: "p".into(), segredo: "s3".into(), concessao: "client_credentials".into(), ..Default::default() };
        assert_eq!(p.chave(), "oauth:e5f443316d4bc1b197d03a43");
        assert_eq!(PedidoDeToken { segredo: String::new(), ..p.clone() }.chave(), "oauth:2b80a80d93a6719dac4f3fe8");
        let mut c = Segredos::new();
        c.insert(p.chave(), json!({"token": "t", "expira": agora() + 100.}).to_string());
        assert_eq!(p.guardado(&c).unwrap().0, "t");
        c.insert(p.chave(), json!({"token": "t", "expira": agora() + 20.}).to_string());
        assert!(p.guardado(&c).is_none());
    }
}
