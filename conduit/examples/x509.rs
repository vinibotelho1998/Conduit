//! Mostra o que há num certificado: `x509 arquivo senha`.
use conduit::nucleo::x509::{self, Chave};

fn main() {
    let v: Vec<String> = std::env::args().collect();
    match x509::ler(&std::fs::read(&v[1]).unwrap(), v.get(2).map_or("", String::as_str)) {
        Err(e) => println!("ERRO {e:#}"),
        Ok(id) => {
            for c in &id.cadeia {
                match x509::ficha(c) {
                    Ok(f) => println!("{} | {} | {} dias | {:?} | {}", f.nome(), f.quem_assinou(), f.dias(), f.nomes, &f.digital[..23]),
                    Err(e) => println!("ficha ruim: {e:#}"),
                }
            }
            println!("chave: {}", match id.chave {
                Some(Chave::Pkcs8(k)) => format!("pkcs8 {}", k.len()),
                Some(Chave::Pkcs1(k)) => format!("pkcs1 {}", k.len()),
                Some(Chave::Sec1(k)) => format!("sec1 {}", k.len()),
                None => "não tem".into(),
            });
        }
    }
}
