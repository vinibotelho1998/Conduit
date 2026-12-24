//! Lê pedidos em JSON, um por linha, e devolve o código de cada linguagem. Serve à conferência que
//! roda o que foi gerado contra um servidor local.
use conduit::nucleo::{codigo_gerado as cg, envio::*, modelo::*, variaveis::juntar};
use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, io::BufRead, path::Path};

fn main() {
    let v = juntar(&Arvore::default(), &[], &[]);
    for l in std::io::stdin().lock().lines().map_while(Result::ok) {
        let j: Value = serde_json::from_str(&l).unwrap();
        let t = |k: &str| j[k].as_str().unwrap_or_default().to_owned();
        let mut r = Request::novo(&t("metodo"), &t("url"));
        r.separar_query();
        r.headers = j["headers"].as_array().unwrap().iter().map(|h| Linha::nova(h[0].as_str().unwrap(), h[1].as_str().unwrap())).collect();
        r.corpo = Corpo::novo(Modo::TODOS.into_iter().find(|m| m.chave() == j["modo"]).unwrap(), t("texto"));
        r.corpo.arquivo = t("arquivo");
        r.corpo.partes = j["partes"].as_array().into_iter().flatten().map(|h| {
            let mut l = Linha::nova(h[0].as_str().unwrap(), h[1].as_str().unwrap());
            l.virar_arquivo(h[2] == true);
            l
        }).collect();
        let c = Contexto { raiz: Path::new("/"), linhagem: &[], variaveis: &v, segredos: &BTreeMap::default(), certificados: Default::default(), cookies: Default::default(), proxy: Default::default(), esconder: true };
        let p = preparar(&r, &c);
        let codigos: Map<String, Value> = cg::Linguagem::TODAS.into_iter().map(|l| (format!("{l:?}"), cg::gerar(l, &p).into())).collect();
        println!("{}", json!({"codigos": codigos, "url": p.pedido.url, "metodo": p.pedido.metodo, "headers": p.pedido.headers, "corpo": p.corpo}));
    }
}
