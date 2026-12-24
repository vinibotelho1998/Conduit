use super::*;

fn regra(onde: &str, conta: Conta, alvo: &str) -> Regra {
    Regra { onde: onde.into(), conta, alvo: alvo.into() }
}

/// Uma collection com tudo que o Conduit guarda.
fn completa() -> (No, Vec<Ambiente>) {
    let arquivo = |k: &str, v: &str| {
        let mut l = Linha::nova(k, v);
        l.virar_arquivo(true);
        l
    };
    let mut a = Request::novo("POST", "{{baseUrl}}/a/{{id}}");
    a.params = vec![Linha::nova("q", "ção & 100%+"), Linha::nova("off", "1").desligada(true)];
    a.headers = vec![Linha::nova("X-A", "um: dois"), Linha::nova("X-B", "2").desligada(true)];
    a.corpo = Corpo::novo(Modo::Json, "{\n  \"a\": \"}\",\n  \"b\": [1, {}]\n}");
    a.auth = Auth::nova(TipoDeAuth::Bearer, &[("token", "{{token}}")]);
    a.docs = "Uma linha\n\n- outra { linha\n}".into();
    a.regras = vec![regra("data.token", Conta::Guardar, "token"), regra("status", Conta::Igual, "201"), regra("[\"status\"].x[0]", Conta::Contem, "ok"), regra("tempo", Conta::Menor, "500"), regra("header.x-id", Conta::Existe, "")];
    let mut b = Request::novo("PUT", "https://b.c:8443/x");
    b.corpo = Corpo { modo: Modo::Partes, partes: vec![Linha::nova("nome", "v"), arquivo("arq", "/tmp/a b.txt"), Linha::nova("z", "1").desligada(true)], ..Default::default() };
    b.auth = Auth::nova(TipoDeAuth::OAuth2, &[("tokenUrl", "https://t/x"), ("clientId", "c"), ("clientSecret", "{{token}}"), ("scope", "a b"), ("clientAuth", "header")]);
    b.ajustes.seguir = false;
    let mut c = Request::novo("POST", "https://b.c/g");
    c.corpo = Corpo { variaveis: "{\n  \"a\": 1\n}".into(), ..Corpo::novo(Modo::GraphQl, "query {\n  a { b }\n}") };
    c.auth = Auth::nova(TipoDeAuth::Nenhuma, &[]);
    let mut d = Request::novo("POST", "https://b.c/f");
    d.corpo = Corpo::novo(Modo::Formulario, "a=1&b={{id}}&c=%26+x&vazio=");
    d.auth = Auth::nova(TipoDeAuth::Chave, &[("key", "k"), ("value", "{{token}}"), ("in", "query")]);
    let mut e = Request::novo("POST", "https://b.c/arq");
    e.corpo = Corpo { modo: Modo::Arquivo, arquivo: "/tmp/x.bin".into(), ..Default::default() };
    let mut f = Request::novo("GET", "https://b.c/t");
    f.corpo = Corpo::novo(Modo::Texto, "linha 1\n  linha 2");
    f.headers = vec![Linha::nova("Content-Type", "text/plain")];
    let dentro = No::pasta("Dentro", vec![No::request("e", e), No::request("f", f)]);
    let mut p = No::pasta("Pasta 1", vec![No::request("c", c), No::request("d", d), dentro]);
    p.grupo_mut().unwrap().auth = Auth::nova(TipoDeAuth::Basic, &[("username", "u"), ("password", "{{token}}")]);
    let mut col = No::collection("Tudo", vec![No::request("a: primeiro", a), p, No::request("b", b)]);
    let g = col.grupo_mut().unwrap();
    g.variaveis = vec![Linha::nova("id", "7"), Linha::nova("baseUrl", "http://base"), Linha::segredo("token", "s3")];
    g.auth = Auth::nova(TipoDeAuth::Bearer, &[("token", "literal")]);
    (col, vec![Ambiente::novo("Produção", vec![Linha::nova("baseUrl", "http://prod"), Linha::segredo("senha", "abc")]), Ambiente::novo("Local", vec![Linha::nova("baseUrl", "http://local")])])
}

/// Tudo que importa, sem os ids, para comparar ida e volta.
fn retrato(v: &[No], fundo: usize, s: &mut Vec<String>) {
    for n in v {
        let r = "  ".repeat(fundo);
        match n.como_request() {
            Some(q) => {
                let l = |v: &[Linha]| v.iter().map(|l| format!("{}{}={}{}", if l.ligada { "" } else { "~" }, l.chave, l.valor, if l.e_arquivo() { "@" } else { "" })).collect::<Vec<_>>().join("|");
                let auth = |a: &Auth| format!("{:?} {}", a.tipo(), ["token", "username", "password", "key", "value", "in", "tokenUrl", "clientId", "clientSecret", "scope", "clientAuth"].iter().map(|c| a.campo(c)).collect::<Vec<_>>().join(","));
                s.push(format!("{r}{} {} {} [{}] [{}] {:?} {:?} v{:?} [{}] {:?} | {} | {} | {:?} | {:?}", n.nome, q.metodo, q.url, l(&q.params), l(&q.headers), q.corpo.modo, q.corpo.texto, q.corpo.variaveis, l(&q.corpo.partes), q.corpo.arquivo, auth(&q.auth), q.ajustes.seguir, q.docs, q.regras.iter().map(|r| format!("{} {:?} {}", r.onde, r.conta, r.alvo)).collect::<Vec<_>>()));
            }
            None => {
                s.push(format!("{r}{}/ {:?}", n.nome, n.como_grupo().unwrap().auth.tipo()));
                retrato(n.itens(), fundo + 1, s);
            }
        }
    }
}

fn pasta(n: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("conduit-formatos-{n}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

/// O que sai daqui volta igual, nos três formatos que guardam tudo.
#[test]
fn ida_e_volta() {
    let (c, envs) = completa();
    for (f, nome) in [(Formato::Postman, "x.json"), (Formato::Insomnia, "x.json"), (Formato::Bruno, "")] {
        let p = pasta(f.nome());
        let destino = p.join(nome);
        exportar(&[&c], &envs, f, &destino, true).unwrap();
        let z = importar(&destino).unwrap();
        assert_eq!((z.formato, z.avisos.len()), (f, 0), "{:?}", z.avisos);
        let (mut antes, mut depois) = (Vec::new(), Vec::new());
        retrato(std::slice::from_ref(&c), 0, &mut antes);
        retrato(&z.collections, 0, &mut depois);
        for (a, d) in antes.iter().zip(&depois) {
            assert_eq!(a, d, "{}", f.nome());
        }
        assert_eq!(antes.len(), depois.len());
        let g = z.collections[0].como_grupo().unwrap();
        let mut v: Vec<(&str, &str)> = g.variaveis.iter().map(|l| (l.chave.as_str(), l.valor.as_str())).collect();
        v.sort();
        assert_eq!(v, [("baseUrl", "http://base"), ("id", "7"), ("token", "s3")], "{}", f.nome());
        let envs_de = |z: &Trazido| z.ambientes.iter().map(|e| format!("{}:{}", e.nome, e.valores.iter().map(|l| format!("{}={}", l.chave, l.valor)).collect::<Vec<_>>().join(","))).collect::<BTreeSet<_>>();
        match f {
            Formato::Postman => {
                let e = importar(&p.join("producao.postman_environment.json")).unwrap();
                assert!(e.ambientes[0].valores[1].secreta && e.ambientes[0].valores[1].valor == "abc");
            }
            Formato::Bruno => assert_eq!(envs_de(&z), ["Local:baseUrl=http://local", "Produção:baseUrl=http://prod,senha="].map(str::to_owned).into()),
            _ => assert_eq!(envs_de(&z), ["Local:baseUrl=http://local", "Produção:baseUrl=http://prod,senha=abc"].map(str::to_owned).into()),
        }
        fs::remove_dir_all(p).unwrap();
    }
}

#[test]
fn sem_segredo_e_sem_segredo_mesmo() {
    let (c, envs) = completa();
    for f in Formato::SAIDA {
        let p = pasta(&format!("seco-{}", f.nome()));
        let avisos = exportar(&[&c], &envs, f, &p.join("x"), false).unwrap();
        assert!(avisos.iter().any(|a| a.starts_with("Credencial escrita direto ficou de fora: Tudo")), "{avisos:?}");
        let mut tudo = String::new();
        let mut fila = vec![p.clone()];
        while let Some(d) = fila.pop() {
            for e in fs::read_dir(d).unwrap().flatten() {
                if e.path().is_dir() { fila.push(e.path()) } else { tudo += &fs::read_to_string(e.path()).unwrap() }
            }
        }
        assert!(tudo.len() > 500 && !tudo.contains("literal") && !tudo.contains("s3\"") && !tudo.contains("abc"), "{}", f.nome());
        fs::remove_dir_all(p).unwrap();
    }
}

#[test]
fn openapi_vai_e_volta() {
    let (c, envs) = completa();
    let p = pasta("openapi");
    for nome in ["x.json", "x.yaml"] {
        exportar(&[&c], &envs, Formato::OpenApi, &p.join(nome), true).unwrap();
        let z = importar(&p.join(nome)).unwrap();
        assert_eq!(z.resumo(), "1 collection, 3 pastas, 6 requests, 2 ambientes", "{nome}");
        let mut s = Vec::new();
        retrato(&z.collections, 0, &mut s);
        let s = s.join("\n");
        assert!(s.contains("a: primeiro POST {{baseUrl}}/a/{{id}} [~q=ção & 100%+|~off=1] [~X-A=um: dois|~X-B=2] Json"), "{s}");
        assert!(s.contains("Partes") && s.contains("arq=@") && s.contains("OAuth2") && s.contains("Chave"), "{s}");
    }
    fs::remove_dir_all(p).unwrap();
}

#[test]
fn postman_do_mundo() {
    let v = json!({"info": {"name": "P", "schema": "https://schema.getpostman.com/json/collection/v2.0.0/collection.json"}, "variable": [{"key": "n", "value": 0}, {"key": "s", "value": true, "type": "secret"}],
        "auth": {"type": "bearer", "bearer": {"token": "t"}},
        "item": [
            {"name": "A", "request": {"method": "get", "url": {"raw": "http://a.b/u/:id/:tipo?x=a%20b&y=1+1", "query": [{"key": "x", "value": "a%20b"}, {"key": "y", "value": "1+1"}], "variable": [{"key": "id", "value": "5"}]}},
             "event": [{"listen": "test", "script": {"exec": ["// comentário", "var j = pm.response.json();", "pm.test('ok', function () {", "  pm.response.to.have.status(200);", "  pm.expect(j.itens[0].nome).to.eql(\"x\");", "});", "pm.environment.set(\"tk\", j.token);"]}}]},
            {"name": "B", "request": {"url": {"host": ["a", "b"], "path": ["u", ":id"], "variable": [{"key": "id", "value": "6"}]}, "auth": {"type": "awsv4"}}, "event": [{"listen": "test", "script": {"exec": "console.log(1)"}}]},
            {"name": "C", "request": "http://c/?q=1"},
        ]});
    let z = importar_texto(&v.to_string(), "x").unwrap();
    let c = &z.collections[0];
    let r = c.itens()[0].como_request().unwrap();
    assert_eq!((r.metodo.as_str(), r.url.as_str()), ("GET", "http://a.b/u/{{id}}/{{tipo}}"));
    assert_eq!((r.params[0].valor.as_str(), r.params[1].valor.as_str()), ("a b", "1 1"));
    assert_eq!(r.regras, [regra("status", Conta::Igual, "200"), regra("itens[0].nome", Conta::Igual, "x"), regra("token", Conta::Guardar, "tk")]);
    assert_eq!(c.itens()[1].como_request().unwrap().url, "https://a.b/u/6");
    assert_eq!(c.itens()[2].como_request().unwrap().params[0].valor, "1");
    let g = c.como_grupo().unwrap();
    assert_eq!(g.auth.campo("token"), "t");
    assert_eq!(g.variaveis.iter().map(|l| format!("{}={}", l.chave, l.valor)).collect::<Vec<_>>(), ["n=0", "s=true", "id=5", "tipo="]);
    assert!(g.variaveis[1].secreta);
    assert_eq!(z.avisos, ["Autenticação awsv4 não tem igual aqui: B", "Script não veio, só o que cabia em regra: B"]);
}

#[test]
fn insomnia_do_mundo() {
    let v5 = "type: collection.insomnia.rest/5.0\nname: Loja\nmeta:\n  id: wrk_1\ncollection:\n  - name: Pedidos\n    meta:\n      id: fld_1\n      sortKey: -1\n    headers:\n      - name: X-T\n        value: \"1\"\n    children:\n      - url: \"{{ _.api.url }}/p/:id\"\n        name: Um\n        meta:\n          id: req_1\n          sortKey: 2\n        method: GET\n        pathParameters:\n          - name: id\n            value: \"9\"\n        authentication:\n          type: bearer\n          token: \"{{ _['tk-1'] }}\"\n        scripts:\n          afterResponse: |-\n            insomnia.environment.set(\"tk\", insomnia.response.json().a.b);\n      - url: http://x/{% uuid 'v4' %}\n        name: Dois\n        meta:\n          id: req_2\n          sortKey: 1\n        method: POST\n        body:\n          mimeType: application/graphql\n          text: '{\"query\":\"{ a }\",\"variables\":{\"x\":1}}'\nenvironments:\n  name: Base\n  data:\n    api:\n      url: http://base\n  subEnvironments:\n    - name: Prod\n      data:\n        api:\n          url: http://prod\n";
    let z = importar_texto(v5, "x").unwrap();
    let c = &z.collections[0];
    assert_eq!((c.nome.as_str(), z.resumo().as_str()), ("Loja", "1 collection, 1 pasta, 2 requests, 1 ambiente"));
    let p = c.itens()[0].itens();
    assert_eq!((p[0].nome.as_str(), p[1].nome.as_str()), ("Dois", "Um"));
    let um = p[1].como_request().unwrap();
    assert_eq!((um.url.as_str(), um.auth.campo("token").as_str(), um.headers[0].chave.as_str()), ("{{api.url}}/p/{{id}}", "{{tk-1}}", "X-T"));
    assert_eq!(um.regras, [regra("a.b", Conta::Guardar, "tk")]);
    let dois = p[0].como_request().unwrap();
    assert_eq!((dois.url.as_str(), dois.corpo.modo, dois.corpo.texto.as_str()), ("http://x/{{$guid}}", Modo::GraphQl, "{ a }"));
    assert_eq!(c.como_grupo().unwrap().variaveis.iter().map(|l| format!("{}={}", l.chave, l.valor)).collect::<Vec<_>>(), ["api.url=http://base", "id=9"]);
    assert_eq!(z.ambientes[0].valores[0], Linha::nova("api.url", "http://prod"));
}

/// Ambientes soltos na raiz, sem um "Base" em cima: são ambientes de escolher, e o repetido entra uma vez só.
#[test]
fn insomnia_com_ambientes_na_raiz() {
    let env = |id: &str, w: &str, nome: &str, url: &str| format!(r#"{{"_id":"{id}","_type":"environment","parentId":"{w}","name":"{nome}","data":{{"base":"{url}"}}}}"#);
    let req = |id: &str, w: &str| format!(r#"{{"_id":"{id}","_type":"request","parentId":"{w}","name":"{id}","method":"GET","url":"{{{{ _.base }}}}/x"}}"#);
    let v4 = format!(
        r#"{{"_type":"export","__export_format":4,"resources":[{{"_id":"w1","_type":"workspace","name":"A"}},{{"_id":"w2","_type":"workspace","name":"B"}},{},{},{},{},{},{}]}}"#,
        req("r1", "w1"),
        req("r2", "w2"),
        env("e1", "w1", "Local", "http://l"),
        env("e2", "w1", "Produção", "http://p"),
        env("e3", "w2", "Local", "http://l"),
        env("e4", "w2", "Base Environment", "http://b"),
    );
    let z = importar_texto(&v4, "x").unwrap();
    assert_eq!(z.resumo(), "2 collections, 2 requests, 2 ambientes");
    assert_eq!(z.ambientes.iter().map(|e| (e.nome.as_str(), e.valores[0].valor.as_str())).collect::<Vec<_>>(), [("Local", "http://l"), ("Produção", "http://p")]);
    // O "Base" não se escolhe: vira variável da collection dele.
    let vars = |i: usize| z.collections[i].como_grupo().unwrap().variaveis.iter().map(|l| l.valor.clone()).collect::<Vec<_>>();
    assert_eq!((vars(0), vars(1)), (vec![], vec!["http://b".to_owned()]));
}

#[test]
fn bruno_antigo_e_novo() {
    // O jeito do Conduit 1, com o corpo sem recuo.
    let t = "meta {\n  name: A\n  type: http\n  seq: 1\n}\n\npost {\n  url: http://a/:id\n  body: json\n  auth: none\n}\n\nbody:json {\n{\n  \"a\": {\"b\": 1}\n}\n}\n\nheaders {\n  ~X: 1\n}\n";
    let mut vars = Vec::new();
    let (n, seq) = request(t, &mut vars);
    let r = n.como_request().unwrap();
    assert_eq!((seq, r.corpo.texto.as_str(), r.headers[0].ligada, r.url.as_str()), (1, "{\n  \"a\": {\"b\": 1}\n}", false, "http://a/{{id}}"));
    fn request(t: &str, vars: &mut Vec<Linha>) -> (No, i64) {
        let _ = vars;
        let p = pasta("bru").join("x.bru");
        fs::write(&p, t).unwrap();
        let mut z = importar(&p).unwrap();
        fs::remove_dir_all(p.parent().unwrap()).unwrap();
        let mut c = z.collections.pop().unwrap();
        (c.grupo_mut().unwrap().itens.remove(0), 1)
    }
}

#[test]
fn openapi_do_mundo() {
    let t = r##"
openapi: 3.1.0
info: {title: Loja, version: "1"}
servers:
  - url: https://{regiao}.loja.com/v1/
    variables: {regiao: {default: sul}}
  - {url: http://localhost:8080, description: Local}
security: [{jwt: []}]
tags: [{name: Pedidos}]
paths:
  /pedidos/{id}:
    parameters:
      - {name: id, in: path, required: true, schema: {type: integer}, example: 7}
    get:
      tags: [Pedidos]
      summary: Um pedido
      parameters:
        - {name: campos, in: query, schema: {type: array, items: {type: string, enum: [a, b]}}}
        - {$ref: "#/components/parameters/Rastro"}
      responses:
        "200": {description: Achou, content: {application/json: {example: {id: 7}}}}
    put:
      tags: [Pedidos]
      operationId: trocar
      security: []
      requestBody:
        content:
          application/json:
            schema: {$ref: "#/components/schemas/Pedido"}
      responses: {}
  /foto:
    post:
      security: [{chave: []}]
      requestBody:
        content:
          multipart/form-data:
            schema: {type: object, properties: {arq: {type: string, format: binary}, nome: {type: string, default: x}}}
components:
  parameters:
    Rastro: {name: X-Rastro, in: header, required: true, schema: {type: string, format: uuid}}
  securitySchemes:
    jwt: {type: http, scheme: bearer}
    chave: {type: apiKey, in: query, name: k}
  schemas:
    Base: {type: object, properties: {id: {type: integer, readOnly: true}, quando: {type: string, format: date}}}
    Pedido:
      allOf:
        - $ref: "#/components/schemas/Base"
        - type: object
          properties:
            pai: {$ref: "#/components/schemas/Pedido"}
            itens: {type: array, items: {type: [string, "null"], examples: [caneta]}}
"##;
    let z = importar_texto(t, "x").unwrap();
    let mut s = Vec::new();
    retrato(&z.collections, 0, &mut s);
    assert_eq!(s.len(), 6, "{s:#?}");
    let c = &z.collections[0];
    let g = c.como_grupo().unwrap();
    assert_eq!(g.variaveis.iter().map(|l| format!("{}={}{}", l.chave, l.valor, if l.secreta { " secreta" } else { "" })).collect::<Vec<_>>(), ["baseUrl=https://sul.loja.com/v1", "token= secreta", "id=7", "apiKey= secreta"]);
    assert_eq!(z.ambientes.iter().map(|e| e.nome.as_str()).collect::<Vec<_>>(), ["sul.loja.com/v1", "Local"]);
    let p = c.itens()[0].itens();
    let um = p[0].como_request().unwrap();
    assert_eq!((um.url.as_str(), um.params[0].valor.as_str(), um.params[0].ligada, um.headers[0].ligada, um.exemplos.len(), um.auth.tipo()), ("{{baseUrl}}/pedidos/{{id}}", "a", false, true, 1, TipoDeAuth::Herdar));
    let dois = p[1].como_request().unwrap();
    assert_eq!((p[1].nome.as_str(), dois.auth.tipo()), ("trocar", TipoDeAuth::Nenhuma));
    assert_eq!(serde_json::from_str::<Value>(&dois.corpo.texto).unwrap(), json!({"quando": "2026-01-01", "pai": null, "itens": ["caneta"]}));
    let foto = c.itens()[1].itens()[0].como_request().unwrap();
    assert!(foto.corpo.partes[0].e_arquivo() && foto.corpo.partes[1].valor == "x" && foto.auth.campo("in") == "query");
    let velha = json!({"swagger": "2.0", "info": {}, "host": "a.b", "basePath": "/v2/", "schemes": ["http", "https"], "paths": {"/x": {"post": {"parameters": [{"in": "formData", "name": "f", "type": "file"}, {"in": "query", "name": "n", "type": "integer", "required": true}]}, "put": {"parameters": [{"in": "body", "name": "b", "schema": {"type": "object", "properties": {"a": {"type": "boolean"}}}}]}}}});
    let z = importar_texto(&velha.to_string(), "Nome").unwrap();
    let c = &z.collections[0];
    assert_eq!((c.nome.as_str(), c.como_grupo().unwrap().variaveis[0].valor.as_str()), ("Nome", "https://a.b/v2"));
    assert!(c.itens()[0].como_request().unwrap().corpo.partes[0].e_arquivo());
    assert_eq!(c.itens()[1].como_request().unwrap().corpo.texto, "{\n  \"a\": false\n}");
}

#[test]
fn har_sem_o_que_e_da_pagina() {
    let e = |m: &str, u: &str, tipo: &str, h: Value| json!({"request": {"method": m, "url": u, "headers": h, "postData": {"mimeType": "application/json", "text": "{\"a\":1}"}}, "response": {"content": {"mimeType": tipo}}});
    let v = json!({"log": {"entries": [
        e("GET", "https://a.b/x.png", "image/png", json!([])),
        e("POST", "https://a.b/api/x?y=1", "application/json", json!([{"name": ":authority", "value": "a.b"}, {"name": "Authorization", "value": "Bearer segredo1"}, {"name": "cookie", "value": "s=1"}, {"name": "X-A", "value": "1"}])),
        e("POST", "https://a.b/api/x?y=1", "application/json", json!([])),
    ]}});
    let z = importar_texto(&v.to_string(), "Rede").unwrap();
    let c = &z.collections[0];
    assert_eq!(z.resumo(), "1 collection, 1 request");
    let r = c.itens()[0].como_request().unwrap();
    assert_eq!((r.auth.campo("token").as_str(), r.headers[0].valor.as_str(), r.headers[1].valor.as_str(), r.corpo.modo), ("{{token}}", "{{cookie}}", "1", Modo::Json));
    assert!(c.como_grupo().unwrap().variaveis.iter().all(|l| l.secreta));
}

#[test]
fn nome_repetido_ganha_numero() {
    let mut a = Arvore { collections: vec![No::collection("X", vec![])], ..Default::default() };
    let mut z = Trazido::novo(Formato::Postman);
    z.collections = vec![No::collection("X", vec![]), No::collection("X", vec![]), No::collection("", vec![])];
    let e = aplicar(&mut a, z);
    assert_eq!((a.collections.iter().map(|c| c.nome.as_str()).collect::<Vec<_>>(), e.renomeados), (vec!["X", "X 2", "X 3", "Importada"], 2));
}

#[test]
fn nao_reconhece_qualquer_coisa() {
    for t in ["{}", "[1]", "oi", "{\"a\":", "a: 1\n  b: 2", ""] {
        assert!(importar_texto(t, "x").is_err(), "{t}");
    }
}
