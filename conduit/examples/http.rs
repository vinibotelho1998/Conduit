//! Envia pedidos descritos em JSON, um por linha, e mostra o resultado de cada um.
use conduit::nucleo::{envio::{CertDoHost, Certificados}, http::{self, *}, rede::Proxy};
use serde_json::{Value, json};

fn main() {
    for linha in std::io::stdin().lines() {
        let v: Value = serde_json::from_str(&linha.unwrap()).unwrap();
        let t = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
        let p = Pedido {
            metodo: v["metodo"].as_str().unwrap_or("GET").into(),
            url: t("url"),
            conferir: v["conferir"].as_bool().unwrap_or(true),
            seguir: true,
            proxy: match t("proxy").as_str() {
                "" => Proxy::Nenhum,
                p => Proxy::Fixo(p.into()),
            },
            certificados: Certificados {
                ca: Some(t("ca")).filter(|c| !c.is_empty()).map(Into::into),
                lista: v["cert"].as_array().map(|c| CertDoHost { host: c[0].as_str().unwrap().into(), arquivo: c[1].as_str().unwrap().into(), senha: c[2].as_str().unwrap().into() }).into_iter().collect(),
            },
            corpo: Some(t("corpo")).filter(|c| !c.is_empty()).map(|c| Parte::Bytes(c.into())).into_iter().collect(),
            ..Default::default()
        };
        let r = match http::enviar(&p, &Default::default(), &mut |_| {}) {
            Ok(r) => {
                let u = r.ultimo();
                json!({"status": u.status, "corpo": String::from_utf8_lossy(&r.corpo).chars().take(200).collect::<String>(), "bytes": r.corpo.len(), "aviso": r.aviso, "tls": u.tls.as_ref().map(|t| format!("{} {} cadeia {} cliente {:?}", t.versao, t.cifra, t.cadeia.len(), t.cliente)), "tempos": format!("{:?}", u.tempos)})
            }
            Err(f) => json!({"erro": f.motivo, "detalhe": f.detalhe, "cadeia": f.passos.last().and_then(|p| p.tls.as_ref()).map(|t| t.cadeia.len())}),
        };
        println!("{r}");
    }
}
