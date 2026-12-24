//! Os cookies do workspace, por host. Ficam fora do git, porque cookie de sessão é credencial.
use anyhow::Result;
use std::{collections::BTreeMap, path::Path};

const ARQUIVO: &str = "cookies/jar.json";

/// Host para nome para valor. Um host com ponto na frente vale também para o que vem abaixo dele.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cookies(pub BTreeMap<String, BTreeMap<String, String>>);

impl Cookies {
    pub fn ler(workspace: &Path) -> Self {
        // Um pedaço estragado não leva o resto junto, e nenhum envio deixa de sair por causa disso.
        let v: serde_json::Value = std::fs::read(workspace.join(ARQUIVO)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let mapa = |v: &serde_json::Value| Some(v.as_object()?.iter().map(|(k, v)| (k.clone(), super::yaml::texto_de(v))).collect());
        Self(v.as_object().into_iter().flatten().filter_map(|(h, c)| Some((h.clone(), mapa(c)?))).collect())
    }

    pub fn gravar(&self, workspace: &Path) -> Result<()> {
        base::dados::gravar_ligeiro(&workspace.join(ARQUIVO), &serde_json::to_vec_pretty(&self.0)?)
    }

    pub fn para(&self, host: &str) -> BTreeMap<String, String> {
        let host = host.to_lowercase();
        let mut v = BTreeMap::new();
        for (h, c) in &self.0 {
            if h.strip_prefix('.').is_some_and(|d| host == d || host.ends_with(h.as_str())) {
                v.extend(c.clone());
            }
        }
        v.extend(self.0.get(&host).cloned().unwrap_or_default());
        v
    }

    /// Guarda o que veio num `Set-Cookie`. Devolve se algo mudou.
    pub fn receber(&mut self, host: &str, linha: &str) -> bool {
        let host = host.to_lowercase();
        let mut partes = linha.split(';');
        let Some((nome, valor)) = partes.next().and_then(|p| p.split_once('=')) else { return false };
        let (nome, valor) = (nome.trim(), valor.trim());
        if nome.is_empty() {
            return false;
        }
        let (mut dono, mut morto, mut idade) = (host.clone(), false, false);
        for a in partes {
            let (k, v) = a.split_once('=').unwrap_or((a, ""));
            let v = v.trim();
            match k.trim().to_lowercase().as_str() {
                "max-age" => {
                    // Max-Age manda mais que Expires.
                    idade = true;
                    morto = v.parse::<i64>().is_ok_and(|n| n <= 0);
                }
                "expires" if !idade => morto = data(v).is_some_and(|d| d <= chrono::Utc::now().timestamp()),
                "domain" => {
                    let d = v.trim_start_matches('.').to_lowercase();
                    if d.contains('.') && d.parse::<std::net::IpAddr>().is_err() && (host == d || host.ends_with(&format!(".{d}"))) {
                        dono = format!(".{d}");
                    }
                }
                _ => {}
            }
        }
        let antes = self.0.clone();
        if morto {
            for h in [&host, &dono] {
                if let Some(c) = self.0.get_mut(h) {
                    c.remove(nome);
                }
            }
            self.0.retain(|_, c| !c.is_empty());
        } else {
            self.0.entry(dono).or_default().insert(nome.into(), valor.into());
        }
        self.0 != antes
    }

    pub fn total(&self) -> usize {
        self.0.values().map(BTreeMap::len).sum()
    }
}

/// `Wed, 21 Oct 2026 07:28:00 GMT` e as variações com hífen.
fn data(t: &str) -> Option<i64> {
    let limpo = t.split_once(',').map_or(t, |(_, r)| r).trim().replace('-', " ");
    let limpo = limpo.trim_end_matches("GMT").trim_end_matches("UTC").trim();
    ["%d %b %Y %H:%M:%S", "%d %b %y %H:%M:%S"].iter().find_map(|f| chrono::NaiveDateTime::parse_from_str(limpo, f).ok()).filter(|d| chrono::Datelike::year(d) > 100).map(|d| d.and_utc().timestamp())
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn recebe_devolve_e_esquece() {
        let mut c = Cookies::default();
        assert!(c.receber("api.a.com", "sessao=abc==; Path=/; HttpOnly"));
        assert!(!c.receber("api.a.com", "sessao=abc==; Path=/; HttpOnly"));
        assert!(c.receber("api.a.com", "geral=1; Domain=.a.com; Expires=Wed, 21 Oct 2099 07:28:00 GMT"));
        assert!(!c.receber("api.a.com", "nada"));
        assert_eq!(c.para("API.a.com").len(), 2);
        assert_eq!(c.para("outro.a.com").into_iter().collect::<Vec<_>>(), [("geral".to_owned(), "1".to_owned())]);
        assert!(c.para("xa.com").is_empty());
        // Ninguém põe cookie no domínio dos outros.
        c.receber("api.a.com", "mau=1; Domain=b.com");
        assert!(c.para("b.com").is_empty());
        assert!(c.receber("api.a.com", "sessao=x; Expires=Thu, 01-Jan-1970 00:00:00 GMT"));
        assert!(c.receber("api.a.com", "geral=; Domain=a.com; Max-Age=0"));
        assert_eq!(c.para("api.a.com").keys().collect::<Vec<_>>(), ["mau"]);
    }
}
