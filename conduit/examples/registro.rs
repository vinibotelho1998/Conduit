//! Mexe no registro de workspaces, uma ordem em JSON por linha. Só para comparar com o Conduit 1.
use conduit::nucleo::workspaces::{self, Criado, Registro};
use serde_json::{Value, json};
use std::io::BufRead;

fn main() {
    let raiz = workspaces::raiz();
    for l in std::io::stdin().lock().lines() {
        let v: Value = serde_json::from_str(&l.unwrap()).unwrap();
        let t = |i: usize| v[i].as_str().unwrap_or_default().to_owned();
        let mut r = Registro::ler(&raiz).unwrap();
        let s: anyhow::Result<Value> = (|| {
            Ok(match t(0).as_str() {
                "criar" => match r.criar(&t(1), None)? {
                    Criado::Novo(w) => json!([w.id, w.cor]),
                    Criado::Voltou(w) => json!([w.id, w.cor, "voltou"]),
                },
                "renomear" => json!(r.renomear(&t(1), &t(2)).map(|()| true)?),
                "tirar" => json!(r.tirar(&t(1), v[2] == true)?.is_some()),
                "duplicar" => json!(r.duplicar(&t(1), &t(2))?.id),
                "abrir" => json!(r.abrir(&t(1)).map(|()| true)?),
                "ler" => {
                    let w = r.achar(&t(1)).unwrap();
                    let (_, a, _, _) = workspaces::abrir(&raiz, &w, &workspaces::conta())?;
                    json!([a.total(), a.ambientes.len(), a.ambientes.first().map(|e| e.valores.iter().map(|v| v.valor.clone()).collect::<Vec<_>>())])
                }
                "exemplos" => {
                    let w = r.achar(&t(1)).unwrap();
                    let (mut d, ..) = workspaces::abrir(&raiz, &w, &workspaces::conta())?;
                    d.gravar(&workspaces::exemplos())?;
                    json!(true)
                }
                "lista" => json!([r.lista().iter().map(|w| json!([w.id, w.nome, w.cor])).collect::<Vec<_>>(), r.ativo().map(|w| w.id)]),
                _ => panic!(),
            })
        })();
        println!("{}", s.unwrap_or_else(|e| json!({"erro": format!("{e:#}")})));
    }
}
