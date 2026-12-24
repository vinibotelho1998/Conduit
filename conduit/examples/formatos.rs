//! Importa um arquivo e mostra os requests achatados, para comparar com o Conduit 1.
//! Com `exportar FORMATO DESTINO` antes, grava o que leu em outro formato.
use conduit::nucleo::{formatos::*, modelo::*};
use serde_json::{Value, json};
use std::path::Path;

fn achatar(v: &[No], antes: &str, s: &mut Vec<Value>) {
    for n in v {
        let c = format!("{antes}/{}", n.nome);
        let l = |v: &[Linha]| -> Vec<Value> { v.iter().map(|l| json!([l.chave, l.valor, l.ligada])).collect() };
        match n.como_request() {
            Some(r) => s.push(json!([c, r.metodo, r.url, l(&r.params), l(&r.headers), r.corpo.modo.chave(), r.corpo.texto, r.auth.tipo().chave(), r.docs])),
            None => achatar(n.itens(), &c, s),
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let z = importar(Path::new(a.last().unwrap())).unwrap_or_else(|e| panic!("{e}"));
    if a[0] == "exportar" {
        let f = Formato::SAIDA.into_iter().find(|f| f.nome().eq_ignore_ascii_case(&a[1])).unwrap();
        let avisos = exportar(&z.collections.iter().collect::<Vec<_>>(), &z.ambientes, f, Path::new(&a[2]), true).unwrap();
        println!("{avisos:?}");
        return;
    }
    let mut s = Vec::new();
    achatar(&z.collections, "", &mut s);
    println!("{}", json!({"resumo": z.resumo(), "avisos": z.avisos, "requests": s, "variaveis": z.collections.iter().map(|c| c.como_grupo().unwrap().variaveis.len()).sum::<usize>(), "ambientes": z.ambientes.iter().map(|e| json!([e.nome, e.valores.len()])).collect::<Vec<_>>()}));
}
