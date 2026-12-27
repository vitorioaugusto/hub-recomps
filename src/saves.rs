//! Lista de projetos, leitura dos saves e cópia segura de um para o outro.

use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE, SYSTEMTIME};
use windows_sys::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetSystemTimeAsFileTime};
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::System::Time::FileTimeToSystemTime;

pub const PASTAS: [&str; 2] = ["saves", "storage"];

/// Quantos cabem na roda.
pub const MAXIMO: usize = 8;
/// O código do jogo, que dá nome à pasta de dados em todos os projetos.
const TITULO: &str = "7952987A";

#[derive(Clone, Debug, PartialEq)]
pub struct Projeto {
    pub nome: String,
    pub exe: PathBuf,
    pub dados: Option<PathBuf>,
    pub processos: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Save {
    /// Hora do save em FILETIME (100 ns, UTC).
    pub hora: u64,
    pub slot: String,
    pub versao: u32,
}

/// Lê o `hub.ini` ao lado do programa. Na primeira vez ele não existe, e a lista vem vazia.
pub fn carregar(pasta: &Path) -> Vec<Projeto> {
    ler_ini(&fs::read_to_string(pasta.join("hub.ini")).unwrap_or_default())
}

/// Os sons ficam ligados, a não ser que haja `som = nao` antes do primeiro projeto.
pub fn som_ligado(pasta: &Path) -> bool {
    let texto = fs::read_to_string(pasta.join("hub.ini")).unwrap_or_default();
    let mut antes = texto.trim_start_matches('\u{feff}').lines().map(str::trim).take_while(|l| !l.starts_with('['));
    !antes.any(|l| l.split_once('=').is_some_and(|(c, v)| c.trim() == "som" && ["nao", "não"].contains(&v.trim().to_lowercase().as_str())))
}

pub fn ler_ini(texto: &str) -> Vec<Projeto> {
    let mut lista: Vec<Projeto> = Vec::new();
    for linha in texto.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if linha.is_empty() || linha.starts_with(';') || linha.starts_with('#') {
            continue;
        }
        if let Some(nome) = linha.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            lista.push(Projeto { nome: nome.trim().into(), exe: PathBuf::new(), dados: None, processos: vec![] });
            continue;
        }
        let (Some((chave, valor)), Some(p)) = (linha.split_once('='), lista.last_mut()) else { continue };
        let valor = valor.trim();
        match chave.trim() {
            "abrir" => p.exe = expandir(valor).into(),
            "saves" if !valor.is_empty() => p.dados = Some(expandir(valor).into()),
            "jogo" => p.processos = valor.split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect(),
            _ => {}
        }
    }
    lista.truncate(MAXIMO);
    lista
}

/// Troca `%NOME%` pelo valor da variável do Windows.
fn expandir(texto: &str) -> String {
    let mut fora = String::new();
    let mut resto = texto;
    while let Some(i) = resto.find('%') {
        let Some(f) = resto[i + 1..].find('%') else { break };
        fora.push_str(&resto[..i]);
        fora.push_str(&std::env::var(&resto[i + 1..i + 1 + f]).unwrap_or_default());
        resto = &resto[i + f + 2..];
    }
    fora + resto
}

/// Grava a lista no `hub.ini`, inteira ou nada.
pub fn gravar(pasta: &Path, lista: &[Projeto], som: bool) -> io::Result<()> {
    let mut t = String::from("; Lista do Hub de Recomps. Dá para mudar tudo pelo botão \"Editar lista\" do próprio hub.\n");
    t += if som { "\nsom = sim\n" } else { "\nsom = nao\n" };
    for p in lista {
        let dados = p.dados.as_ref().map(|d| d.display().to_string()).unwrap_or_default();
        t += &format!("\n[{}]\nabrir = {}\nsaves = {dados}\njogo = {}\n", p.nome, p.exe.display(), p.processos.join(", "));
    }
    let novo = pasta.join("hub.ini.novo");
    fs::write(&novo, t)?;
    fs::rename(novo, pasta.join("hub.ini"))
}

/// As palavras do nome do programa que dizem qual é o projeto: `foo-launcher.exe` dá `foo`.
fn palavras(exe: &Path) -> Vec<String> {
    let nome = exe.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    nome.split(['-', '_', ' '])
        .filter(|p| !p.is_empty() && !["launcher", "setup", "win64", "x64", "windows"].contains(&p.to_lowercase().as_str()))
        .map(str::to_owned)
        .collect()
}

/// Um projeto a partir do programa escolhido: nome, pasta de saves e o que conta como jogo aberto.
pub fn projeto_de(exe: &Path, outros: &[Projeto]) -> Projeto {
    let partes = palavras(exe);
    let mut nome = partes.join(" ");
    if nome.is_empty() {
        nome = exe.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned();
    }
    if nome == nome.to_lowercase() {
        nome = nome.chars().take(1).flat_map(char::to_uppercase).chain(nome.chars().skip(1)).collect();
    }
    Projeto { nome: nome.chars().take(24).collect(), exe: exe.into(), dados: achar_dados(exe, outros), processos: jogos_de(exe) }
}

/// Os programas que seguram o save: os da pasta do projeto e o que começar com o nome dele.
pub fn jogos_de(exe: &Path) -> Vec<String> {
    let mut lista = Vec::new();
    let comeco = palavras(exe).join(" ").to_lowercase();
    if comeco.chars().count() >= 4 {
        lista.push(format!("{}*", palavras(exe)[0].to_lowercase()).replace(",", ""));
        if lista[0].chars().count() < 5 {
            lista[0] = format!("{comeco}*");
        }
    }
    let mut achados = Vec::new();
    if let Some(pasta) = exe.parent() {
        em_largura(pasta, 2, 200, &mut |p| {
            for a in fs::read_dir(p).into_iter().flatten().flatten() {
                let n = a.file_name().to_string_lossy().to_lowercase();
                if n.ends_with(".exe") && !["launcher", "unins", "crash", "setup", "redist", ","].iter().any(|x| n.contains(x)) {
                    achados.push(n);
                }
            }
        });
    }
    // Muitos programas juntos não são de um projeto só (a pasta Downloads, por exemplo).
    if achados.len() <= 12 {
        lista.extend(achados);
    }
    lista.dedup();
    lista
}

/// Passa pelas pastas abaixo de `raiz`, das mais próximas para as mais fundas, até um limite.
fn em_largura(raiz: &Path, fundo: usize, limite: usize, ver: &mut dyn FnMut(&Path)) {
    let mut fila = std::collections::VecDeque::from([(raiz.to_owned(), 0)]);
    let mut vistas = 0;
    while let Some((p, nivel)) = fila.pop_front() {
        ver(&p);
        vistas += 1;
        if vistas >= limite {
            return;
        }
        if nivel < fundo {
            for a in fs::read_dir(&p).into_iter().flatten().flatten() {
                if a.file_type().is_ok_and(|t| t.is_dir()) {
                    fila.push_back((a.path(), nivel + 1));
                }
            }
        }
    }
}

fn dados_abaixo(raiz: &Path) -> Vec<PathBuf> {
    let mut fora = Vec::new();
    em_largura(raiz, 5, 4000, &mut |p| {
        if p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(TITULO)) {
            fora.push(p.to_owned());
        }
    });
    fora
}

/// Procura a pasta de dados perto do programa e, com o nome dele, no AppData.
fn achar_dados(exe: &Path, outros: &[Projeto]) -> Option<PathBuf> {
    let mut achadas = exe.parent().map(dados_abaixo).unwrap_or_default();
    let partes: Vec<String> = palavras(exe).iter().map(|p| p.to_lowercase()).filter(|p| p.chars().count() >= 4).collect();
    for base in ["APPDATA", "LOCALAPPDATA"].iter().filter_map(std::env::var_os) {
        for a in fs::read_dir(base).into_iter().flatten().flatten() {
            let n = a.file_name().to_string_lossy().to_lowercase();
            if partes.iter().any(|p| n.contains(p)) {
                achadas.extend(dados_abaixo(&a.path()));
            }
        }
    }
    achadas.retain(|a| !outros.iter().any(|o| o.dados.as_ref() == Some(a)));
    let melhor = achadas.iter().max_by_key(|a| mais_novo(a).map_or(0, |s| s.hora)).cloned();
    if melhor.as_deref().and_then(mais_novo).is_some() { melhor } else { achadas.into_iter().next() }
}

/// A pasta de dados a partir da que a pessoa apontou: ela mesma, uma de dentro ou a de cima.
pub fn dados_de(pasta: &Path) -> Option<PathBuf> {
    if pasta.file_name().is_some_and(|n| n.eq_ignore_ascii_case(TITULO)) || mais_novo(pasta).is_some() {
        return Some(pasta.into());
    }
    if let Some(acima) = pasta.ancestors().skip(1).take(5).find(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(TITULO))) {
        return Some(acima.into());
    }
    if let Some(cima) = pasta.parent().filter(|_| pasta.file_name().is_some_and(|n| n.eq_ignore_ascii_case("saves"))) {
        if mais_novo(cima).is_some() {
            return Some(cima.into());
        }
    }
    dados_abaixo(pasta).into_iter().max_by_key(|a| mais_novo(a).map_or(0, |s| s.hora))
}

/// O save de jogo mais novo da pasta (os `SARC…`; perfil e opções não contam).
pub fn mais_novo(dados: &Path) -> Option<Save> {
    let mut achado: Option<Save> = None;
    for rel in arquivos(&dados.join("saves")).ok()? {
        if rel.file_name()? != "manifest" {
            continue;
        }
        let mut acima = rel.iter().rev().skip(1).filter_map(|p| p.to_str());
        let (Some(versao), Some(slot)) = (acima.next(), acima.next()) else { continue };
        if !slot.starts_with("SARC") {
            continue;
        }
        let Ok(meta) = fs::metadata(dados.join("saves").join(&rel)) else { continue };
        let hora = meta.last_write_time();
        if achado.as_ref().is_none_or(|a| hora > a.hora) {
            let slot = slot.split('~').next().unwrap_or(slot).to_owned();
            achado = Some(Save { hora, slot, versao: versao.trim_start_matches('v').parse().unwrap_or(0) });
        }
    }
    achado
}

/// Todos os arquivos abaixo da pasta, em ordem, com o caminho relativo.
fn arquivos(raiz: &Path) -> io::Result<Vec<PathBuf>> {
    fn andar(raiz: &Path, pasta: &Path, fora: &mut Vec<PathBuf>) -> io::Result<()> {
        for item in fs::read_dir(pasta)? {
            let item = item?;
            if item.file_type()?.is_dir() {
                andar(raiz, &item.path(), fora)?;
            } else {
                fora.push(item.path().strip_prefix(raiz).unwrap().to_owned());
            }
        }
        Ok(())
    }
    let mut fora = Vec::new();
    andar(raiz, raiz, &mut fora)?;
    fora.sort();
    Ok(fora)
}

fn copiar_pasta(de: &Path, para: &Path) -> io::Result<()> {
    fs::create_dir_all(para)?;
    for item in fs::read_dir(de)? {
        let item = item?;
        let destino = para.join(item.file_name());
        if item.file_type()?.is_dir() {
            copiar_pasta(&item.path(), &destino)?;
        } else {
            fs::copy(item.path(), destino)?;
        }
    }
    Ok(())
}

/// Copia e compara byte a byte. Devolve quantos arquivos foram.
fn copiar_conferindo(de: &Path, para: &Path) -> Result<usize, String> {
    let erro = |e: io::Error| format!("Não consegui copiar: {e}");
    copiar_pasta(de, para).map_err(erro)?;
    let (a, b) = (arquivos(de).map_err(erro)?, arquivos(para).map_err(erro)?);
    if a != b {
        return Err("A cópia ficou com arquivos diferentes.".into());
    }
    for rel in &a {
        if fs::read(de.join(rel)).map_err(erro)? != fs::read(para.join(rel)).map_err(erro)? {
            return Err(format!("O arquivo {} não ficou igual.", rel.display()));
        }
    }
    Ok(a.len())
}

/// Copia o save de `de` para `para`. A ordem importa: o destino só é trocado depois de o
/// backup dele e a cópia nova estarem conferidos, e volta ao que era se a troca falhar.
pub fn transferir(de: &Path, para: &Path, backup: &Path) -> Result<usize, String> {
    if mais_novo(de).is_none() {
        return Err("A origem não tem save.".into());
    }
    if de == para {
        return Err("Origem e destino são o mesmo.".into());
    }
    let levar: Vec<&str> = PASTAS.into_iter().filter(|p| de.join(p).is_dir()).collect();
    let nova = |p: &str| para.join(format!("{p}.hub-novo"));
    let velha = |p: &str| para.join(format!("{p}.hub-antigo"));
    for p in &levar {
        if velha(p).exists() {
            return Err(format!("Sobrou a pasta {} de uma cópia interrompida.", velha(p).display()));
        }
        if para.join(p).is_dir() {
            copiar_conferindo(&para.join(p), &backup.join(p)).map_err(|e| format!("Backup falhou, nada mudou. {e}"))?;
        }
    }
    let mut total = 0;
    for p in &levar {
        // Só pode ser resto de uma cópia nossa que parou no meio, nunca o save em uso.
        let _ = fs::remove_dir_all(nova(p));
        match copiar_conferindo(&de.join(p), &nova(p)) {
            Ok(n) => total += n,
            Err(e) => {
                levar.iter().for_each(|p| drop(fs::remove_dir_all(nova(p))));
                return Err(format!("Nada mudou. {e}"));
            }
        }
    }
    let mut trocadas: Vec<&str> = Vec::new();
    for p in &levar {
        let atual = para.join(p);
        let havia = atual.exists();
        let troca = if havia { fs::rename(&atual, velha(p)) } else { Ok(()) }.and_then(|()| {
            fs::rename(nova(p), &atual).inspect_err(|_| {
                if havia {
                    let _ = fs::rename(velha(p), &atual);
                }
            })
        });
        if let Err(e) = troca {
            for t in &trocadas {
                let _ = fs::rename(para.join(t), nova(t));
                let _ = fs::rename(velha(t), para.join(t));
            }
            levar.iter().for_each(|p| drop(fs::remove_dir_all(nova(p))));
            return Err(format!("O destino está em uso e ficou como era. {e}"));
        }
        trocadas.push(p);
    }
    levar.iter().for_each(|p| drop(fs::remove_dir_all(velha(p))));
    Ok(total)
}

/// A cópia do save mais recente para todos os outros: quem recebe e quem fica de fora.
#[derive(Clone, Debug, PartialEq)]
pub struct Lote {
    pub de: usize,
    pub vai: Vec<usize>,
    /// Quem não recebe, com o motivo.
    pub fora: Vec<(usize, &'static str)>,
}

pub const IGUAL: &str = "já tem esse save";
pub const ABERTO: &str = "está aberto";
pub const SEM_PASTA: &str = "sem pasta de saves";

/// Monta o lote a partir do save mais novo. Sem nenhum save, não há lote.
pub fn lote(projetos: &[Projeto], saves: &[Option<Save>], aberto: &dyn Fn(&Projeto) -> bool) -> Option<Lote> {
    let topo = saves.iter().flatten().map(|s| s.hora).max()?;
    let de = saves.iter().position(|s| s.as_ref().is_some_and(|s| s.hora == topo))?;
    let mut l = Lote { de, vai: vec![], fora: vec![] };
    for (i, p) in projetos.iter().enumerate().filter(|(i, _)| *i != de) {
        // Uma pasta que sumiu (projeto desinstalado, disco fora) não é recriada.
        if !p.dados.as_ref().is_some_and(|d| d.is_dir()) {
            l.fora.push((i, SEM_PASTA));
        } else if saves[i].as_ref().is_some_and(|s| s.hora == topo) {
            l.fora.push((i, IGUAL));
        } else if aberto(p) {
            l.fora.push((i, ABERTO));
        } else {
            l.vai.push(i);
        }
    }
    Some(l)
}

/// O nome do programa do projeto que está aberto agora, se houver.
/// `larp*` vale para todo nome que começa assim; launchers não contam.
pub fn aberto(processos: &[String]) -> Option<String> {
    let bate = |nome: &str| {
        !nome.contains("launcher")
            && processos.iter().any(|p| match p.strip_suffix('*') {
                Some(inicio) => nome.starts_with(inicio),
                None => nome == p,
            })
    };
    unsafe {
        let lista = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if lista == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut item: PROCESSENTRY32W = std::mem::zeroed();
        item.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut mais = Process32FirstW(lista, &mut item) != 0;
        let mut achado = None;
        while mais && achado.is_none() {
            let fim = item.szExeFile.iter().position(|c| *c == 0).unwrap_or(260);
            let nome = String::from_utf16_lossy(&item.szExeFile[..fim]).to_lowercase();
            if bate(&nome) && vivo(item.th32ProcessID) {
                achado = Some(nome);
            }
            mais = Process32NextW(lista, &mut item) != 0;
        }
        CloseHandle(lista);
        achado
    }
}

/// Um processo já encerrado pode continuar na lista do Windows; ele não segura o save.
unsafe fn vivo(id: u32) -> bool {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
        if p.is_null() {
            return true;
        }
        let mut codigo = 0;
        let leu = GetExitCodeProcess(p, &mut codigo) != 0;
        CloseHandle(p);
        !leu || codigo == 259
    }
}

pub fn agora() -> u64 {
    unsafe {
        let mut f: FILETIME = std::mem::zeroed();
        GetSystemTimeAsFileTime(&mut f);
        (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64
    }
}

const DIA: u64 = 864_000_000_000;

fn local(hora: u64) -> (u64, SYSTEMTIME) {
    unsafe {
        let f = FILETIME { dwLowDateTime: hora as u32, dwHighDateTime: (hora >> 32) as u32 };
        let (mut l, mut s): (FILETIME, SYSTEMTIME) = std::mem::zeroed();
        FileTimeToLocalFileTime(&f, &mut l);
        FileTimeToSystemTime(&l, &mut s);
        ((l.dwHighDateTime as u64) << 32 | l.dwLowDateTime as u64, s)
    }
}

pub fn quando(hora: u64) -> String {
    let (l, s) = local(hora);
    let hm = format!("{:02}:{:02}", s.wHour, s.wMinute);
    match (local(agora()).0 / DIA).checked_sub(l / DIA) {
        Some(0) => format!("hoje, {hm}"),
        Some(1) => format!("ontem, {hm}"),
        _ => format!("{:02}/{:02}, {hm}", s.wDay, s.wMonth),
    }
}

/// Duração curta: `12 min`, `2 h 14 min`, `3 dias`.
pub fn duracao(d: u64) -> String {
    let min = d / 600_000_000;
    match min {
        0 => "menos de 1 min".into(),
        1..60 => format!("{min} min"),
        60..1440 if min % 60 == 0 => format!("{} h", min / 60),
        60..1440 => format!("{} h {} min", min / 60, min % 60),
        1440..2880 => "1 dia".into(),
        _ => format!("{} dias", min / 1440),
    }
}

/// Data e hora para nome de pasta.
pub fn carimbo() -> String {
    unsafe {
        let mut s: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut s);
        format!(
            "{:04}-{:02}-{:02} {:02}h{:02}m{:02}s{:03}",
            s.wYear, s.wMonth, s.wDay, s.wHour, s.wMinute, s.wSecond, s.wMilliseconds
        )
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn pasta(nome: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("hub-teste-{}-{nome}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn save(dados: &Path, slot: &str, versao: u32, corpo: &str) {
        let p = dados.join("saves/0009/0000").join(slot).join(format!("v{versao}"));
        fs::create_dir_all(&p).unwrap();
        fs::write(p.join("manifest"), "m").unwrap();
        fs::write(p.join("dados"), corpo).unwrap();
        fs::create_dir_all(dados.join("storage")).unwrap();
        fs::write(dados.join("storage/s"), corpo).unwrap();
    }

    #[test]
    fn copia_troca_tudo_e_guarda_o_antigo() {
        let r = pasta("troca");
        let (a, b, k) = (r.join("a"), r.join("b"), r.join("k"));
        save(&a, "SARC0015~x", 10, "novo");
        save(&b, "SARC0013~y", 3, "antigo");
        fs::write(b.join("settings.ini"), "meu").unwrap();
        assert_eq!(transferir(&a, &b, &k), Ok(3));
        assert_eq!(arquivos(&a.join("saves")).unwrap(), arquivos(&b.join("saves")).unwrap());
        assert_eq!(mais_novo(&a), mais_novo(&b));
        assert_eq!(fs::read_to_string(k.join("saves/0009/0000/SARC0013~y/v3/dados")).unwrap(), "antigo");
        assert_eq!(fs::read_to_string(k.join("storage/s")).unwrap(), "antigo");
        assert_eq!(fs::read_to_string(b.join("settings.ini")).unwrap(), "meu");
        assert_eq!(fs::read_dir(&b).unwrap().count(), 3);
        fs::remove_dir_all(r).unwrap();
    }

    #[test]
    fn destino_vazio_recebe_e_origem_vazia_nao_apaga() {
        let r = pasta("vazio");
        let (a, b, k) = (r.join("a"), r.join("b"), r.join("k"));
        save(&a, "SARC0001~x", 1, "x");
        assert!(transferir(&b, &a, &k).is_err());
        assert!(transferir(&a, &a, &k).is_err());
        assert!(mais_novo(&a).is_some());
        assert_eq!(transferir(&a, &b, &k), Ok(3));
        assert_eq!(mais_novo(&a), mais_novo(&b));
        fs::remove_dir_all(r).unwrap();
    }

    #[test]
    fn destino_em_uso_fica_como_era() {
        use std::os::windows::fs::OpenOptionsExt;
        let r = pasta("uso");
        let (a, b, k) = (r.join("a"), r.join("b"), r.join("k"));
        save(&a, "SARC0015~x", 10, "novo");
        save(&b, "SARC0013~y", 3, "antigo");
        // Leitura permitida (o backup passa), mas não renomear nem apagar; `storage` é a segunda troca.
        let preso = fs::OpenOptions::new().read(true).share_mode(1).open(b.join("storage/s")).unwrap();
        assert!(transferir(&a, &b, &k).is_err());
        drop(preso);
        assert_eq!(mais_novo(&b).unwrap().versao, 3);
        assert_eq!(fs::read_to_string(b.join("storage/s")).unwrap(), "antigo");
        assert_eq!(fs::read_dir(&b).unwrap().count(), 2);
        fs::remove_dir_all(r).unwrap();
    }

    #[test]
    fn projeto_novo_acha_saves_e_volta_do_ini() {
        let r = pasta("novo");
        fs::create_dir_all(r.join("bin")).unwrap();
        for e in ["zzhubteste-launcher.exe", "Uninstall.exe", "bin/zzmotor.exe"] {
            fs::write(r.join(e), "").unwrap();
        }
        let dados = r.join("data").join(TITULO);
        save(&dados, "SARC0001~x", 4, "x");
        let p = projeto_de(&r.join("zzhubteste-launcher.exe"), &[]);
        assert_eq!((p.nome.as_str(), p.dados.as_ref()), ("Zzhubteste", Some(&dados)));
        assert_eq!(p.processos, ["zzhubteste*", "zzmotor.exe"]);
        assert_eq!(projeto_de(&r.join("zzhubteste-launcher.exe"), &[p.clone()]).dados, None);
        for a in [r.clone(), r.join("data"), dados.clone(), dados.join("saves"), dados.join("saves/0009/0000")] {
            assert_eq!(dados_de(&a), Some(dados.clone()), "{}", a.display());
        }
        assert_eq!(dados_de(&r.join("bin")), None);
        let sem = Projeto { nome: "Só abre".into(), dados: None, ..p.clone() };
        assert!(carregar(&r).is_empty());
        assert!(som_ligado(&r));
        gravar(&r, &[p.clone(), sem.clone()], false).unwrap();
        assert!(!som_ligado(&r));
        gravar(&r, &[p.clone(), sem.clone()], true).unwrap();
        assert!(som_ligado(&r));
        assert_eq!(carregar(&r), [p, sem]);
        fs::remove_dir_all(r).unwrap();
    }

    #[test]
    fn lote_leva_o_mais_novo_e_diz_quem_fica_de_fora() {
        let r = pasta("lote");
        let p = |nome: &str| Projeto { nome: nome.into(), exe: PathBuf::new(), dados: Some(r.join(nome)), processos: vec![] };
        let mut ps: Vec<_> = ["velho", "novo", "igual", "aberto", "vazio", "sumiu", "solto"].map(p).into();
        ps[6].dados = None;
        save(&r.join("velho"), "SARC0001~x", 1, "velho");
        save(&r.join("aberto"), "SARC0001~x", 1, "aberto");
        std::thread::sleep(std::time::Duration::from_millis(30));
        save(&r.join("novo"), "SARC0002~x", 2, "novo");
        transferir(&r.join("novo"), &r.join("igual"), &r.join("k0")).unwrap();
        fs::create_dir_all(r.join("vazio")).unwrap();
        let le = || ps.iter().map(|p| p.dados.as_deref().and_then(mais_novo)).collect::<Vec<_>>();
        let l = lote(&ps, &le(), &|p| p.nome == "aberto").unwrap();
        assert_eq!((l.de, l.vai.as_slice()), (1, &[0, 4][..]));
        assert_eq!(l.fora, [(2, IGUAL), (3, ABERTO), (5, SEM_PASTA), (6, SEM_PASTA)]);
        for i in l.vai {
            transferir(&r.join("novo"), ps[i].dados.as_ref().unwrap(), &r.join(format!("k{i}"))).unwrap();
        }
        assert_eq!(fs::read_to_string(r.join("velho/storage/s")).unwrap(), "novo");
        assert_eq!(fs::read_to_string(r.join("aberto/storage/s")).unwrap(), "aberto");
        assert!(!r.join("sumiu").exists());
        assert!(lote(&ps, &le(), &|_| false).unwrap().vai == [3]);
        assert_eq!(lote(&ps, &vec![None; 7], &|_| false), None);
        fs::remove_dir_all(r).unwrap();
    }

    #[test]
    fn perfil_nao_conta_como_save() {
        let r = pasta("perfil");
        save(&r, "Player~x", 9, "p");
        assert_eq!(mais_novo(&r), None);
        fs::remove_dir_all(r).unwrap();
    }

    #[test]
    fn ini_e_textos() {
        let l = ler_ini(include_str!("teste.ini"));
        assert_eq!(l.len(), 5);
        assert!(l.iter().all(|p| !p.exe.as_os_str().is_empty() && !p.processos.is_empty()));
        assert_eq!(duracao(134 * 600_000_000), "2 h 14 min");
        assert!(quando(agora()).starts_with("hoje"));
        assert!(aberto(&["nao-existe.exe".into()]).is_none());
        let eu = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().to_lowercase();
        assert_eq!(aberto(&[eu.clone()]), Some(eu));
    }
}
