//! Hub de Recomps: uma roda para escolher qual projeto abrir e levar o save de um para o outro.
#![windows_subsystem = "windows"]

mod desenho;
mod escolher;
mod saves;
mod som;

use std::cell::RefCell;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use ab_glyph::FontVec;
use tiny_skia::{IntSize, Pixmap};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, SHDefExtractIconW, ShellExecuteW};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use desenho::{Alvo, Cena, Estado, Fontes, ICONE, LADO, Rascunho};
use saves::{Lote, Projeto, Save};
use som::{Som, Tipo};

const RELOGIO: usize = 1;
const ABRE_MS: f32 = 420.0;
const FECHA_MS: f32 = 240.0;

struct App {
    projetos: Vec<Projeto>,
    saves: Vec<Option<Save>>,
    icones: Vec<Option<Pixmap>>,
    realce: Vec<f32>,
    estado: Estado,
    alvo: Alvo,
    fontes: Fontes,
    pasta: PathBuf,
    escala: f32,
    comeco: Instant,
    /// Desde quando a roda está sumindo para fechar.
    saindo: Option<Instant>,
    anima: bool,
    andando: bool,
    passo: Instant,
    seguindo: bool,
    copia: Option<Receiver<Noticia>>,
    som: Som,
    quadro: Pixmap,
    dc: HDC,
    bits: *mut u8,
}

thread_local!(static APP: RefCell<Option<App>> = const { RefCell::new(None) });

type Copiado = Result<usize, String>;

/// O que a cópia, em outra linha de execução, conta para a janela.
enum Noticia {
    Um(Copiado),
    /// No "para todos": quantos já acabaram.
    Passo(usize),
    Todos(Vec<(usize, Copiado)>),
}

/// O que fazer depois de soltar o `App`: estas chamadas do Windows voltam para a nossa janela.
enum Depois {
    Nada,
    Fechar,
    /// A roda já sumiu: fecha a janela.
    Destruir,
    Lancar(usize),
    PedirExe,
    PedirPasta,
}

fn largo(t: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    t.as_ref().encode_wide().chain([0]).collect()
}

fn fontes() -> Option<Fontes> {
    let pasta = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into())).join("Fonts");
    let le = |nomes: [&str; 2]| nomes.iter().find_map(|n| FontVec::try_from_vec(std::fs::read(pasta.join(n)).ok()?).ok());
    Some(Fontes { normal: le(["segoeui.ttf", "arial.ttf"])?, forte: le(["seguisb.ttf", "arialbd.ttf"])? })
}

/// Uma imagem de 32 bits do Windows, de cima para baixo. Quem chama apaga a imagem e o `HDC`.
unsafe fn imagem(lado: i32) -> Option<(HDC, HBITMAP, *mut u8)> {
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = lado;
        info.bmiHeader.biHeight = -lado;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut bits = null_mut();
        let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bmp.is_null() {
            DeleteDC(dc);
            return None;
        }
        SelectObject(dc, bmp);
        Some((dc, bmp, bits.cast()))
    }
}

/// O ícone do programa, no tamanho pedido.
fn icone(exe: &Path, lado: i32) -> Option<Pixmap> {
    unsafe {
        let mut ic = null_mut();
        if SHDefExtractIconW(largo(exe).as_ptr(), 0, 0, &mut ic, null_mut(), lado as u32) != 0 || ic.is_null() {
            return None;
        }
        let feito = imagem(lado).map(|(dc, bmp, bits)| {
            DrawIconEx(dc, 0, 0, ic, lado, lado, 0, null_mut(), DI_NORMAL);
            GdiFlush();
            let mut d = std::slice::from_raw_parts(bits, (lado * lado * 4) as usize).to_vec();
            DeleteDC(dc);
            DeleteObject(bmp);
            for p in d.chunks_exact_mut(4) {
                p.swap(0, 2);
                p[3] = p[3].max(p[0]).max(p[1]).max(p[2]);
            }
            d
        });
        DestroyIcon(ic);
        Pixmap::from_vec(feito?, IntSize::from_wh(lado as u32, lado as u32)?)
    }
}

fn avisar(texto: &str) {
    unsafe { MessageBoxW(null_mut(), largo(texto).as_ptr(), largo("Hub de Recomps").as_ptr(), MB_ICONWARNING) };
}

/// O aviso final do "para todos": quem recebeu, quem não e por quê.
fn saldo(projetos: &[Projeto], saves: &[Option<Save>], l: &Lote, fim: &[(usize, Copiado)]) -> Estado {
    let nome = |i: usize| projetos[i].nome.as_str();
    let bons: Vec<&str> = fim.iter().filter(|(_, r)| r.is_ok()).map(|(i, _)| nome(*i)).collect();
    let erros: Vec<String> = fim.iter().filter_map(|(i, r)| Some(format!("{}: {}", nome(*i), r.as_ref().err()?))).collect();
    let mut partes = Vec::new();
    if !bons.is_empty() {
        let hora = saves[l.de].as_ref().map(|s| saves::quando(s.hora)).unwrap_or_default();
        let (tem, antigo) = if bons.len() == 1 { ("tem", "O antigo está") } else { ("têm", "Os antigos estão") };
        partes.push(format!("{} agora {tem} o save de {hora}. {antigo} em backups, na pasta do hub.", desenho::juntar(&bons)));
    }
    partes.extend(erros.iter().map(|e| format!("Não copiei para o {e}")));
    if !l.fora.is_empty() {
        partes.push(format!("De fora: {}.", desenho::de_fora(l, projetos)));
    }
    let titulo = match (bons.is_empty(), erros.is_empty()) {
        (_, true) => "Save copiado",
        (true, _) => "Não copiei",
        _ => "Copiei só para alguns",
    };
    Estado::Aviso { titulo: titulo.into(), texto: partes.join(" "), bom: erros.is_empty() }
}

impl App {
    fn ler_saves(&mut self) {
        self.saves = self.projetos.iter().map(|p| p.dados.as_deref().and_then(saves::mais_novo)).collect();
    }

    /// Relê o que depende da lista de projetos e abre a roda de novo.
    fn remontar(&mut self) {
        let tam = ((ICONE + 8.0) * self.escala).round() as i32;
        self.icones = self.projetos.iter().map(|p| icone(&p.exe, tam)).collect();
        self.realce = vec![0.0; self.projetos.len()];
        self.ler_saves();
        self.comeco = Instant::now();
    }

    fn lista(&self) -> Estado {
        Estado::Lista(self.projetos.len(), self.som.ligado)
    }

    fn editar(&mut self, janela: HWND, lugar: Option<usize>, p: Projeto) {
        let save = p.dados.as_deref().and_then(saves::mais_novo);
        self.ir(janela, Estado::Editar(Box::new(Rascunho { lugar, p, save, recado: String::new() })));
    }

    /// Um programa escolhido ou arrastado: troca o do projeto em edição ou começa um novo.
    fn recebe_exe(&mut self, janela: HWND, exe: PathBuf) {
        if !exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
            self.aviso("Isso não é um .exe", "Escolha o programa que abre o jogo, com final .exe.".into(), false);
        } else if let Estado::Editar(r) = &mut self.estado {
            r.p.processos = saves::jogos_de(&exe);
            r.p.exe = exe;
            r.recado.clear();
            self.som.tocar(Tipo::Clique);
        } else if self.projetos.len() >= saves::MAXIMO {
            self.aviso("A roda está cheia", "Cabem 8 projetos. Tire um da lista para pôr outro.".into(), false);
        } else {
            let p = saves::projeto_de(&exe, &self.projetos);
            self.editar(janela, None, p);
            self.som.tocar(Tipo::Clique);
        }
        self.mexer(janela);
    }

    fn recebe_pasta(&mut self, janela: HWND, pasta: PathBuf) {
        let Estado::Editar(r) = &mut self.estado else { return };
        match saves::dados_de(&pasta) {
            Some(d) => {
                r.save = saves::mais_novo(&d);
                r.p.dados = Some(d);
                r.recado.clear();
                self.som.tocar(Tipo::Save);
            }
            None => {
                r.recado = "Não achei saves do jogo nessa pasta".into();
                self.som.tocar(Tipo::Erro);
            }
        }
        self.mexer(janela);
    }

    fn salvar(&mut self, janela: HWND, mut r: Rascunho) {
        r.p.nome = r.p.nome.trim().to_owned();
        let outro = |(j, o): (usize, &Projeto)| Some(j) != r.lugar && o.dados.is_some() && o.dados == r.p.dados;
        if r.p.nome.is_empty() {
            r.recado = "Escreva um nome".into();
        } else if let Some(j) = self.projetos.iter().enumerate().position(outro) {
            r.recado = format!("O {} já usa essa pasta de saves", self.projetos[j].nome);
        } else {
            let mut nova = self.projetos.clone();
            match r.lugar {
                Some(i) => nova[i] = r.p.clone(),
                None => nova.push(r.p.clone()),
            }
            match saves::gravar(&self.pasta, &nova, self.som.ligado) {
                Ok(()) => {
                    self.som.tocar(Tipo::Pronto);
                    self.projetos = nova;
                    self.remontar();
                    return self.ir(janela, Estado::Abrir);
                }
                Err(e) => r.recado = format!("Não gravei: {e}"),
            }
        }
        self.som.tocar(Tipo::Erro);
        self.ir(janela, Estado::Editar(Box::new(r)));
    }

    fn tirar(&mut self, janela: HWND, i: usize) {
        let mut nova = self.projetos.clone();
        let p = nova.remove(i);
        match saves::gravar(&self.pasta, &nova, self.som.ligado) {
            Ok(()) => {
                self.projetos = nova;
                self.remontar();
                self.aviso("Saiu da lista", format!("O {} não aparece mais na roda. Nada dele foi apagado do PC.", p.nome), true);
            }
            Err(e) => self.aviso("Não gravei a lista", e.to_string(), false),
        }
        self.mexer(janela);
    }

    /// Liga ou desliga os sons e guarda a escolha.
    fn trocar_som(&mut self, janela: HWND) {
        self.som.ligado = !self.som.ligado;
        if let Err(e) = saves::gravar(&self.pasta, &self.projetos, self.som.ligado) {
            self.aviso("Não gravei a escolha", e.to_string(), false);
            return self.mexer(janela);
        }
        let (lista, alvo) = (self.lista(), self.alvo);
        self.ir(janela, lista);
        self.alvo = alvo;
    }

    /// Letras digitadas entram no nome do projeto em edição.
    fn letra(&mut self, janela: HWND, c: u32) {
        let Estado::Editar(r) = &mut self.estado else { return };
        match char::from_u32(c) {
            Some('\u{8}') => drop(r.p.nome.pop()),
            Some(c) if !c.is_control() && !"[]".contains(c) && r.p.nome.chars().count() < 24 => r.p.nome.push(c),
            _ => return,
        }
        r.recado.clear();
        self.mexer(janela);
    }

    fn abertura(&self) -> f32 {
        if self.anima { (self.comeco.elapsed().as_secs_f32() * 1000.0 / ABRE_MS).min(1.0) } else { 1.0 }
    }

    /// Quanto da roda ainda se vê, de 1 a 0 enquanto fecha.
    fn visivel(&self) -> f32 {
        let Some(s) = self.saindo else { return 1.0 };
        let k = (s.elapsed().as_secs_f32() * 1000.0 / FECHA_MS).min(1.0);
        1.0 - k * k * (3.0 - 2.0 * k)
    }

    /// Começa a sumir; o relógio fecha a janela no fim. Falso se é para fechar já.
    fn sair(&mut self, janela: HWND, som: Tipo) -> bool {
        self.som.tocar(som);
        if self.anima && self.saindo.is_none() {
            self.saindo = Some(Instant::now());
            self.mexer(janela);
        }
        self.anima
    }

    fn pintar(&mut self, janela: HWND) {
        let cena = Cena {
            projetos: &self.projetos,
            saves: &self.saves,
            icones: &self.icones,
            realce: &self.realce,
            estado: &self.estado,
            alvo: self.alvo,
            abertura: self.abertura(),
        };
        desenho::desenhar(&mut self.quadro, &self.fontes, self.escala, &cena);
        let origem = self.quadro.data();
        unsafe {
            GdiFlush();
            let destino = std::slice::from_raw_parts_mut(self.bits, origem.len());
            for (d, o) in destino.chunks_exact_mut(4).zip(origem.chunks_exact(4)) {
                d.copy_from_slice(&[o[2], o[1], o[0], o[3]]);
            }
            let tam = SIZE { cx: self.quadro.width() as i32, cy: self.quadro.height() as i32 };
            let zero = POINT { x: 0, y: 0 };
            let mistura = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: (self.visivel() * 255.0).round() as u8,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(janela, null_mut(), null(), &tam, self.dc, &zero, 0, &mistura, ULW_ALPHA);
        }
    }

    /// Liga o relógio; ele para sozinho quando nada mais se move.
    fn mexer(&mut self, janela: HWND) {
        if !self.andando {
            self.andando = true;
            self.passo = Instant::now();
            unsafe { SetTimer(janela, RELOGIO, 10, None) };
        }
    }

    fn relogio(&mut self, janela: HWND) -> Depois {
        let dt = self.passo.elapsed().as_secs_f32();
        self.passo = Instant::now();
        while let Some(n) = self.copia.as_ref().and_then(|c| c.try_recv().ok()) {
            match n {
                Noticia::Passo(n) => {
                    if let Estado::CopiandoTodos(_, feitos) = &mut self.estado {
                        *feitos = n;
                    }
                }
                Noticia::Um(fim) => {
                    self.copia = None;
                    self.terminou(fim);
                }
                Noticia::Todos(fim) => {
                    self.copia = None;
                    self.ler_saves();
                    if let Estado::CopiandoTodos(l, _) = &self.estado {
                        self.estado = saldo(&self.projetos, &self.saves, l, &fim);
                        let bom = matches!(self.estado, Estado::Aviso { bom: true, .. });
                        self.som.tocar(if bom { Tipo::Pronto } else { Tipo::Erro });
                    }
                }
            }
        }
        let mut parado = self.abertura() >= 1.0 && self.copia.is_none();
        for (i, r) in self.realce.iter_mut().enumerate() {
            let meta = if self.alvo == Alvo::Fatia(i) { 1.0 } else { 0.0 };
            if *r != meta {
                let novo = if self.anima { *r + (meta - *r) * (1.0 - (-dt * 18.0).exp()) } else { meta };
                *r = if (novo - meta).abs() < 0.01 { meta } else { novo };
                parado &= *r == meta;
            }
        }
        self.pintar(janela);
        if self.saindo.is_some() {
            return if self.visivel() <= 0.0 { Depois::Destruir } else { Depois::Nada };
        }
        if parado {
            self.andando = false;
            unsafe { KillTimer(janela, RELOGIO) };
        }
        Depois::Nada
    }

    fn apontar(&mut self, janela: HWND, alvo: Alvo) {
        if self.alvo != alvo {
            self.alvo = alvo;
            if alvo != Alvo::Nada {
                self.som.tocar(Tipo::Passar);
            }
            self.mexer(janela);
        }
    }

    fn ir(&mut self, janela: HWND, estado: Estado) {
        // Sem nenhum projeto não há o que abrir nem editar: volta para a página de adicionar.
        let vazia = self.projetos.is_empty() && matches!(estado, Estado::Abrir | Estado::Lista(..));
        self.estado = if vazia { Estado::Tutorial(2) } else { estado };
        self.alvo = Alvo::Nada;
        self.mexer(janela);
    }

    fn aviso(&mut self, titulo: &str, texto: String, bom: bool) {
        self.som.tocar(if bom { Tipo::Pronto } else { Tipo::Erro });
        self.estado = Estado::Aviso { titulo: titulo.into(), texto, bom };
        self.alvo = Alvo::Nada;
    }

    /// Faz o que o clique pede e toca o som dele, se a própria ação não tocou outro.
    fn clicar(&mut self, janela: HWND, alvo: Alvo) -> Depois {
        let antes = self.som.pedidos;
        let depois = self.agir(janela, alvo);
        if alvo != Alvo::Nada && self.som.pedidos == antes && !matches!(depois, Depois::Fechar | Depois::Lancar(_)) {
            let save = matches!(self.estado, Estado::De | Estado::Para(_) | Estado::Confirmar(..) | Estado::Todos(_))
                || matches!(self.estado, Estado::Copiando(..) | Estado::CopiandoTodos(..));
            self.som.tocar(if save { Tipo::Save } else { Tipo::Clique });
        }
        depois
    }

    /// Volta uma tela, pelo Esc ou pelo botão direito.
    fn recuar(&mut self, janela: HWND) -> Depois {
        let depois = self.voltar(janela);
        if self.copia.is_none() && !matches!(depois, Depois::Fechar) {
            self.som.tocar(Tipo::Voltar);
        }
        depois
    }

    fn agir(&mut self, janela: HWND, alvo: Alvo) -> Depois {
        match (self.estado.clone(), alvo) {
            (Estado::Abrir, Alvo::Fatia(i)) => {
                let outro = (0..self.projetos.len())
                    .filter(|j| *j != i)
                    .find_map(|j| Some((j, saves::aberto(&self.projetos[j].processos)?)));
                if let Some((j, exe)) = outro {
                    let nome = &self.projetos[j].nome;
                    let texto = format!("O {nome} ainda está aberto ({exe}). Dois ao mesmo tempo não cabem na memória.");
                    self.aviso("Feche o outro primeiro", texto, false);
                } else if !self.projetos[i].exe.is_file() {
                    let texto = format!("Não achei {}. Se mudou de pasta, use Editar lista.", self.projetos[i].exe.display());
                    self.aviso("Programa não encontrado", texto, false);
                } else {
                    return Depois::Lancar(i);
                }
                self.mexer(janela);
            }
            (Estado::Abrir, Alvo::Botao(0)) => {
                self.ler_saves();
                self.ir(janela, Estado::De);
            }
            (Estado::Abrir, Alvo::Botao(1)) => return Depois::Fechar,
            (Estado::Abrir, Alvo::Botao(_)) => {
                let lista = self.lista();
                self.ir(janela, lista);
            }
            (Estado::Tutorial(2), Alvo::Botao(0)) => return Depois::PedirExe,
            (Estado::Tutorial(i), Alvo::Botao(0)) => self.ir(janela, Estado::Tutorial(i + 1)),
            (Estado::Tutorial(_), Alvo::Botao(_)) => return self.voltar(janela),
            (Estado::Lista(..), Alvo::Fatia(i)) => {
                let p = self.projetos[i].clone();
                self.editar(janela, Some(i), p);
            }
            (Estado::Lista(..), Alvo::Botao(1)) => self.trocar_som(janela),
            (Estado::Lista(..), Alvo::Botao(2)) => return Depois::PedirExe,
            (Estado::Editar(r), Alvo::Botao(b)) => match (b, r.lugar) {
                (0, _) => self.salvar(janela, *r),
                (2, _) => return Depois::PedirExe,
                (3, _) => return Depois::PedirPasta,
                (4, Some(i)) => self.tirar(janela, i),
                _ => {
                    let lista = self.lista();
                    self.ir(janela, lista);
                }
            },
            (Estado::De, Alvo::Botao(0)) => {
                self.propor_todos();
                self.mexer(janela);
            }
            (Estado::Todos(visto), Alvo::Botao(0)) => {
                // Alguém pode ter jogado com esta tela aberta: se algo mudou, mostra de novo antes de copiar.
                self.propor_todos();
                if self.estado == Estado::Todos(visto.clone()) {
                    self.copiar_todos(visto);
                }
                self.mexer(janela);
            }
            (Estado::De, Alvo::Fatia(i)) => self.ir(janela, Estado::Para(i)),
            (Estado::Para(de), Alvo::Fatia(i)) => self.ir(janela, Estado::Confirmar(de, i)),
            (Estado::Confirmar(de, para), Alvo::Botao(0)) => {
                self.copiar(de, para);
                self.mexer(janela);
            }
            (Estado::Copiando(..) | Estado::CopiandoTodos(..), _) => {}
            (_, Alvo::Botao(_)) => self.ir(janela, Estado::Abrir),
            _ => {}
        }
        Depois::Nada
    }

    /// Mostra o que o "para todos" faria agora, ou por que não há o que fazer.
    fn propor_todos(&mut self) {
        self.ler_saves();
        let Some(l) = saves::lote(&self.projetos, &self.saves, &|p| saves::aberto(&p.processos).is_some()) else {
            return self.aviso("Nenhum save ainda", "Não achei save em nenhum projeto da roda.".into(), false);
        };
        let p = &self.projetos[l.de];
        if let Some(exe) = saves::aberto(&p.processos) {
            let texto = format!("O {} tem o save mais recente e está aberto ({exe}). Copiar agora poderia estragar o save.", p.nome);
            self.aviso("Feche o jogo primeiro", texto, false);
        } else if l.vai.is_empty() {
            let iguais = l.fora.iter().all(|(_, m)| *m == saves::IGUAL);
            let texto = match (l.fora.is_empty(), iguais) {
                (true, _) => format!("Só o {} está na roda.", p.nome),
                (_, true) => "Todos já têm o save mais recente.".into(),
                _ => format!("O mais recente é o do {}. De fora: {}.", p.nome, desenho::de_fora(&l, &self.projetos)),
            };
            self.aviso("Nada para copiar", texto, iguais);
        } else {
            self.estado = Estado::Todos(l);
            self.alvo = Alvo::Nada;
        }
    }

    fn copiar_todos(&mut self, l: Lote) {
        let (projetos, backups, plano) = (self.projetos.clone(), self.pasta.join("backups"), l.clone());
        let (manda, recebe) = channel();
        std::thread::spawn(move || {
            let mut fim = Vec::new();
            for (n, i) in plano.vai.iter().copied().enumerate() {
                let _ = manda.send(Noticia::Passo(n));
                // Um erro num deles não impede os outros. O jogo pode ter sido aberto no meio do caminho.
                let preso = [plano.de, i].into_iter().find(|j| saves::aberto(&projetos[*j].processos).is_some());
                let r = match (preso, &projetos[plano.de].dados, &projetos[i].dados) {
                    (Some(j), ..) => Err(format!("o {} foi aberto.", projetos[j].nome)),
                    (_, Some(a), Some(b)) => {
                        saves::transferir(a, b, &backups.join(format!("{} {}", saves::carimbo(), projetos[i].nome)))
                    }
                    _ => Err("sem pasta de saves.".into()),
                };
                fim.push((i, r));
            }
            manda.send(Noticia::Todos(fim))
        });
        self.copia = Some(recebe);
        self.estado = Estado::CopiandoTodos(l, 0);
        self.alvo = Alvo::Nada;
    }

    fn copiar(&mut self, de: usize, para: usize) {
        for i in [de, para] {
            if let Some(exe) = saves::aberto(&self.projetos[i].processos) {
                let texto = format!("O {} está aberto ({exe}). Copiar agora poderia estragar o save.", self.projetos[i].nome);
                return self.aviso("Feche o jogo primeiro", texto, false);
            }
        }
        let (Some(a), Some(b)) = (self.projetos[de].dados.clone(), self.projetos[para].dados.clone()) else { return };
        let backup = self.pasta.join("backups").join(format!("{} {}", saves::carimbo(), self.projetos[para].nome));
        let (manda, recebe) = channel();
        std::thread::spawn(move || manda.send(Noticia::Um(saves::transferir(&a, &b, &backup))));
        self.copia = Some(recebe);
        self.estado = Estado::Copiando(de, para);
        self.alvo = Alvo::Nada;
    }

    fn terminou(&mut self, fim: Copiado) {
        let Estado::Copiando(_, para) = self.estado else { return };
        self.ler_saves();
        match fim {
            Ok(_) => {
                let hora = self.saves[para].as_ref().map(|s| saves::quando(s.hora)).unwrap_or_default();
                let nome = &self.projetos[para].nome;
                let texto = format!("O {nome} agora tem o save de {hora}. O antigo dele está em backups, na pasta do hub.");
                self.aviso("Save copiado", texto, true);
            }
            Err(e) => self.aviso("Não copiei", e, false),
        }
    }

    fn voltar(&mut self, janela: HWND) -> Depois {
        match self.estado {
            Estado::Abrir | Estado::Tutorial(0) => return Depois::Fechar,
            Estado::Tutorial(i) => self.ir(janela, Estado::Tutorial(i - 1)),
            Estado::Copiando(..) | Estado::CopiandoTodos(..) => {}
            Estado::Todos(_) | Estado::Para(_) => self.ir(janela, Estado::De),
            Estado::Confirmar(de, _) => self.ir(janela, Estado::Para(de)),
            Estado::Editar(_) => {
                let lista = self.lista();
                self.ir(janela, lista);
            }
            _ => self.ir(janela, Estado::Abrir),
        }
        Depois::Nada
    }

    fn tecla(&mut self, janela: HWND, tecla: u16) -> Depois {
        let n = self.projetos.len();
        match tecla {
            VK_ESCAPE => return self.recuar(janela),
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN if n > 0 => {
                let frente = matches!(tecla, VK_RIGHT | VK_DOWN);
                let mut i = if let Alvo::Fatia(i) = self.alvo { i } else if frente { n - 1 } else { 1 % n };
                for _ in 0..n {
                    i = (i + if frente { 1 } else { n - 1 }) % n;
                    if desenho::vale(i, &self.projetos, &self.saves, &self.estado) {
                        self.apontar(janela, Alvo::Fatia(i));
                        break;
                    }
                }
            }
            VK_SPACE if matches!(self.estado, Estado::Editar(_)) => {}
            VK_RETURN | VK_SPACE => {
                let alvo = match (&self.estado, self.alvo) {
                    (Estado::Confirmar(..) | Estado::Todos(_) | Estado::Aviso { .. } | Estado::Editar(_) | Estado::Tutorial(_), Alvo::Nada) => Alvo::Botao(0),
                    (_, a) => a,
                };
                return self.clicar(janela, alvo);
            }
            0x43 if self.estado == Estado::Abrir => return self.clicar(janela, Alvo::Botao(0)),
            _ => {}
        }
        Depois::Nada
    }

    fn ponto(&self, l: LPARAM) -> Alvo {
        let (x, y) = (l as i16 as f32 / self.escala, (l >> 16) as i16 as f32 / self.escala);
        desenho::alvo(x, y, &self.projetos, &self.saves, &self.estado)
    }
}

unsafe extern "system" fn janela_proc(janela: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let feito = APP.with(|a| {
        let mut a = a.try_borrow_mut().ok()?;
        let a = a.as_mut()?;
        Some(match msg {
            WM_TIMER => a.relogio(janela),
            // Sumindo, a roda não obedece a mais nada.
            WM_MOUSEMOVE | WM_LBUTTONUP | WM_RBUTTONUP | WM_KEYDOWN | WM_CHAR | WM_DROPFILES | WM_CLOSE if a.saindo.is_some() => Depois::Nada,
            WM_MOUSEMOVE => {
                if !a.seguindo {
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: janela,
                        dwHoverTime: 0,
                    };
                    a.seguindo = unsafe { TrackMouseEvent(&mut t) } != 0;
                }
                let p = a.ponto(l);
                a.apontar(janela, p);
                Depois::Nada
            }
            WM_MOUSELEAVE => {
                a.seguindo = false;
                a.apontar(janela, Alvo::Nada);
                Depois::Nada
            }
            WM_LBUTTONUP => {
                let p = a.ponto(l);
                a.clicar(janela, p)
            }
            WM_RBUTTONUP => a.recuar(janela),
            WM_KEYDOWN => a.tecla(janela, w as u16),
            WM_CHAR => {
                a.letra(janela, w as u32);
                Depois::Nada
            }
            WM_DROPFILES => {
                let mut nome = [0u16; 1024];
                let n = unsafe { DragQueryFileW(w as _, 0, nome.as_mut_ptr(), 1024) } as usize;
                unsafe { DragFinish(w as _) };
                let p = PathBuf::from(std::ffi::OsString::from_wide(&nome[..n.min(1024)]));
                if a.copia.is_some() || n == 0 {
                } else if p.is_dir() {
                    a.recebe_pasta(janela, p);
                } else {
                    a.recebe_exe(janela, p);
                }
                Depois::Nada
            }
            WM_CLOSE if a.copia.is_none() => Depois::Fechar,
            WM_CLOSE => Depois::Nada,
            WM_ACTIVATE if w & 0xffff != 0 && a.copia.is_none() => {
                a.ler_saves();
                a.mexer(janela);
                return None;
            }
            WM_SETCURSOR if l & 0xffff == HTCLIENT as isize => {
                let mao = !matches!(a.alvo, Alvo::Nada);
                unsafe { SetCursor(LoadCursorW(null_mut(), if mao { IDC_HAND } else { IDC_ARROW })) };
                Depois::Nada
            }
            _ => return None,
        })
    });
    unsafe {
        match feito {
            Some(Depois::Nada) => 0,
            Some(Depois::Fechar) => {
                fechar(janela, Tipo::Fechar);
                0
            }
            Some(Depois::Destruir) => {
                DestroyWindow(janela);
                0
            }
            Some(Depois::Lancar(i)) => {
                lancar(janela, i);
                0
            }
            Some(Depois::PedirExe) => {
                pedir(janela, false);
                0
            }
            Some(Depois::PedirPasta) => {
                pedir(janela, true);
                0
            }
            None if msg == WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            None => DefWindowProcW(janela, msg, w, l),
        }
    }
}

/// Mostra a janela de escolha e entrega o resultado à roda.
fn pedir(janela: HWND, pasta: bool) {
    let inicio = APP.with(|a| match a.borrow().as_ref().map(|a| &a.estado) {
        Some(Estado::Editar(r)) if pasta && r.p.dados.is_some() => r.p.dados.clone(),
        Some(Estado::Editar(r)) => r.p.exe.parent().map(Path::to_owned),
        _ => None,
    });
    let titulo = if pasta { "Escolha a pasta dos saves" } else { "Escolha o programa que abre o jogo" };
    let Some(p) = escolher::escolher(janela, titulo, pasta, inicio.as_deref()) else { return };
    APP.with(|a| {
        if let Some(a) = a.borrow_mut().as_mut() {
            if pasta { a.recebe_pasta(janela, p) } else { a.recebe_exe(janela, p) }
        }
    });
}

/// Fecha com a roda sumindo aos poucos, ou de uma vez se as animações do Windows estão desligadas.
fn fechar(janela: HWND, som: Tipo) {
    if !APP.with(|a| a.borrow_mut().as_mut().is_some_and(|a| a.sair(janela, som))) {
        unsafe { DestroyWindow(janela) };
    }
}

unsafe fn lancar(janela: HWND, i: usize) {
    let Some(exe) = APP.with(|a| a.borrow().as_ref().map(|a| a.projetos[i].exe.clone())) else { return };
    let pasta = largo(exe.parent().unwrap_or(Path::new("")));
    let r = unsafe { ShellExecuteW(janela, null(), largo(&exe).as_ptr(), null(), pasta.as_ptr(), SW_SHOWNORMAL) };
    if r as isize > 32 {
        return fechar(janela, Tipo::Entrar);
    }
    APP.with(|a| {
        if let Some(a) = a.borrow_mut().as_mut() {
            a.aviso("Não abriu", format!("O Windows não conseguiu abrir o {}.", a.projetos[i].nome), false);
            a.mexer(janela);
        }
    });
}

fn main() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let classe = largo("HubDeRecompsRoda");
        let aberta = FindWindowW(classe.as_ptr(), null());
        if !aberta.is_null() {
            SetForegroundWindow(aberta);
            return;
        }
        let Some(fontes) = fontes() else { return avisar("Não achei as fontes do Windows.") };
        let pasta = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.to_owned())).unwrap_or_default();
        let projetos = saves::carregar(&pasta);
        let som = Som::novo(saves::som_ligado(&pasta));

        // No monitor em que o mouse está, no centro; encolhe se a tela for baixa.
        let mut mouse = POINT { x: 0, y: 0 };
        GetCursorPos(&mut mouse);
        let monitor = MonitorFromPoint(mouse, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(monitor, &mut info);
        let (mut dpi, mut _y) = (96, 96);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut _y);
        let area = info.rcWork;
        let cabe = (area.right - area.left).min(area.bottom - area.top) as f32;
        let lado = (LADO * dpi as f32 / 96.0).min(cabe).round().max(200.0);
        let escala = lado / LADO;
        let lado = lado as i32;

        let modulo = GetModuleHandleW(null());
        let mut cls: WNDCLASSW = std::mem::zeroed();
        cls.lpfnWndProc = Some(janela_proc);
        cls.hInstance = modulo;
        cls.lpszClassName = classe.as_ptr();
        cls.hIcon = LoadIconW(modulo, 1 as _);
        RegisterClassW(&cls);
        let (x, y) = ((area.left + area.right - lado) / 2, (area.top + area.bottom - lado) / 2);
        let titulo = largo("Hub de Recomps");
        let estilo = WS_EX_LAYERED | WS_EX_APPWINDOW;
        let janela =
            CreateWindowExW(estilo, classe.as_ptr(), titulo.as_ptr(), WS_POPUP, x, y, lado, lado, null_mut(), null_mut(), modulo, null());
        let (Some((dc, _, bits)), Some(quadro)) = (imagem(lado), Pixmap::new(lado as u32, lado as u32)) else {
            return avisar("Não consegui criar a janela.");
        };
        let mut anima = 1i32;
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut anima).cast(), 0);
        let tam = ((ICONE + 8.0) * escala).round() as i32;
        let n = projetos.len();
        let mut app = App {
            icones: projetos.iter().map(|p| icone(&p.exe, tam)).collect(),
            saves: vec![None; n],
            realce: vec![0.0; n],
            projetos,
            estado: if n == 0 { Estado::Tutorial(0) } else { Estado::Abrir },
            alvo: Alvo::Nada,
            fontes,
            pasta,
            escala,
            comeco: Instant::now(),
            saindo: None,
            anima: anima != 0,
            andando: false,
            passo: Instant::now(),
            seguindo: false,
            copia: None,
            som,
            quadro,
            dc,
            bits,
        };
        app.ler_saves();
        app.comeco = Instant::now();
        app.pintar(janela);
        app.mexer(janela);
        app.som.tocar(Tipo::Abrir);
        APP.with(|a| *a.borrow_mut() = Some(app));
        DragAcceptFiles(janela, 1);
        ShowWindow(janela, SW_SHOW);
        SetForegroundWindow(janela);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if let Some(a) = APP.with(|a| a.borrow_mut().take()) {
            a.som.terminar();
        }
    }
}
