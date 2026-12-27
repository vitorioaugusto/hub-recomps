//! Os sons da roda, feitos por conta na hora: nenhum arquivo de áudio e nada tirado de jogo.

use std::f32::consts::{PI, TAU};
use std::ptr::null_mut;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use windows_sys::Win32::Media::Audio::*;

const TAXA: f32 = 44_100.0;
const VOZES: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tipo {
    Abrir,
    Fechar,
    /// O mouse ou as setas chegaram a outra opção.
    Passar,
    Clique,
    Voltar,
    /// Um passo da cópia de saves.
    Save,
    /// Um recomp foi aberto.
    Entrar,
    Pronto,
    Erro,
}

const TODOS: [Tipo; 9] = [
    Tipo::Abrir,
    Tipo::Fechar,
    Tipo::Passar,
    Tipo::Clique,
    Tipo::Voltar,
    Tipo::Save,
    Tipo::Entrar,
    Tipo::Pronto,
    Tipo::Erro,
];

/// Uma nota que desliza de uma frequência a outra e se apaga.
fn nota(v: &mut Vec<f32>, inicio: f32, dur: f32, de: f32, ate: f32, volume: f32) {
    let (i0, n) = ((inicio * TAXA) as usize, (dur * TAXA) as usize);
    v.resize(v.len().max(i0 + n), 0.0);
    let mut fase = 0.0f32;
    for k in 0..n {
        let x = k as f32 / n as f32;
        fase = (fase + TAU * (de + (ate - de) * x) / TAXA) % TAU;
        let sobe = (k as f32 / TAXA / 0.004).min(1.0);
        v[i0 + k] += (fase.sin() + 0.22 * (2.0 * fase).sin()) * sobe * (-4.5 * x).exp() * (1.0 - x) * volume;
    }
}

/// Um sopro de ar: chiado filtrado, com o tom indo de uma frequência a outra.
fn sopro(v: &mut Vec<f32>, dur: f32, de: f32, ate: f32, volume: f32) {
    let n = (dur * TAXA) as usize;
    v.resize(v.len().max(n), 0.0);
    let (mut acaso, mut a, mut b, mut c) = (0x9E37_79B9u32, 0.0f32, 0.0f32, 0.0f32);
    for (k, s) in v.iter_mut().take(n).enumerate() {
        acaso ^= acaso << 13;
        acaso ^= acaso >> 17;
        acaso ^= acaso << 5;
        let x = k as f32 / n as f32;
        let corta = |f: f32| 1.0 - (-TAU * f / TAXA).exp();
        let f = de * (ate / de).powf(x);
        a += (acaso as f32 / u32::MAX as f32 * 2.0 - 1.0 - a) * corta(f);
        b += (a - b) * corta(f);
        c += (b - c) * corta(f * 0.3);
        *s += (b - c) * (PI * x).sin().powi(2) * volume;
    }
}

fn criar(t: Tipo) -> Vec<i16> {
    let mut v = Vec::new();
    // O pico de cada um: o que toca toda hora é bem mais baixo.
    let pico = match t {
        Tipo::Abrir => {
            sopro(&mut v, 0.42, 300.0, 2600.0, 3.0);
            nota(&mut v, 0.06, 0.42, 392.0, 392.0, 0.5);
            nota(&mut v, 0.16, 0.42, 587.3, 587.3, 0.5);
            0.24
        }
        Tipo::Fechar => {
            sopro(&mut v, 0.3, 2200.0, 260.0, 3.0);
            nota(&mut v, 0.0, 0.3, 523.3, 349.2, 0.5);
            0.2
        }
        Tipo::Passar => {
            nota(&mut v, 0.0, 0.045, 1250.0, 1050.0, 1.0);
            0.07
        }
        Tipo::Clique => {
            nota(&mut v, 0.0, 0.09, 740.0, 620.0, 1.0);
            0.16
        }
        Tipo::Voltar => {
            nota(&mut v, 0.0, 0.11, 494.0, 370.0, 1.0);
            0.16
        }
        Tipo::Save => {
            nota(&mut v, 0.0, 0.12, 587.3, 587.3, 1.0);
            nota(&mut v, 0.06, 0.16, 880.0, 880.0, 0.9);
            0.17
        }
        Tipo::Entrar => {
            sopro(&mut v, 0.6, 200.0, 3800.0, 3.0);
            nota(&mut v, 0.0, 0.6, 130.0, 55.0, 1.3);
            for (i, f) in [293.7, 440.0, 587.3].into_iter().enumerate() {
                nota(&mut v, 0.07 * i as f32, 0.55, f, f, 0.45);
            }
            0.32
        }
        Tipo::Pronto => {
            for (i, f) in [523.3, 659.3, 784.0].into_iter().enumerate() {
                nota(&mut v, 0.085 * i as f32, 0.36, f, f, 0.8);
            }
            0.22
        }
        Tipo::Erro => {
            nota(&mut v, 0.0, 0.16, 233.1, 220.0, 1.0);
            nota(&mut v, 0.13, 0.24, 174.6, 164.8, 1.0);
            0.22
        }
    };
    let maior = v.iter().fold(0.0f32, |m, x| m.max(x.abs())).max(1e-6);
    v.iter().map(|x| (x / maior * pico * 32767.0) as i16).collect()
}

/// Vários sons podem tocar juntos; cada voz é uma saída do Windows, que mistura todas.
struct Voz {
    saida: HWAVEOUT,
    cab: Box<WAVEHDR>,
}

const CAB: u32 = size_of::<WAVEHDR>() as u32;

impl Voz {
    fn nova() -> Option<Voz> {
        let formato = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: TAXA as u32,
            nAvgBytesPerSec: TAXA as u32 * 2,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        unsafe {
            let mut saida = null_mut();
            let ok = waveOutOpen(&mut saida, WAVE_MAPPER, &formato, 0, 0, CALLBACK_NULL) == 0;
            ok.then(|| Voz { saida, cab: Box::new(std::mem::zeroed()) })
        }
    }

    fn livre(&self) -> bool {
        let sinais = unsafe { (&raw const self.cab.dwFlags).read_unaligned() };
        sinais & WHDR_PREPARED == 0 || sinais & WHDR_DONE != 0
    }

    fn parar(&mut self) {
        unsafe {
            waveOutReset(self.saida);
            waveOutUnprepareHeader(self.saida, &mut *self.cab, CAB);
            *self.cab = std::mem::zeroed();
        }
    }

    /// As amostras precisam durar até o som acabar ou a voz parar.
    unsafe fn tocar(&mut self, amostras: &[i16]) {
        self.parar();
        self.cab.lpData = amostras.as_ptr() as *mut u8;
        self.cab.dwBufferLength = size_of_val(amostras) as u32;
        unsafe {
            if waveOutPrepareHeader(self.saida, &mut *self.cab, CAB) == 0 && waveOutWrite(self.saida, &mut *self.cab, CAB) != 0 {
                self.parar();
            }
        }
    }
}

/// Toca o que chega até a roda fechar, e então espera o último som acabar.
fn tocador(pedidos: Receiver<Tipo>) {
    // Só liga o áudio no primeiro som: com o som desligado, nada disso é criado.
    let Ok(primeiro) = pedidos.recv() else { return };
    let sons: Vec<Vec<i16>> = TODOS.into_iter().map(criar).collect();
    let mut vozes: Vec<Voz> = (0..VOZES).map_while(|_| Voz::nova()).collect();
    let mut vez = 0;
    for t in std::iter::once(primeiro).chain(pedidos) {
        if vozes.is_empty() {
            continue;
        }
        let i = vozes.iter().position(Voz::livre).unwrap_or(vez % vozes.len());
        vez = i + 1;
        unsafe { vozes[i].tocar(&sons[t as usize]) };
    }
    let limite = Instant::now() + Duration::from_millis(900);
    while !vozes.iter().all(Voz::livre) && Instant::now() < limite {
        std::thread::sleep(Duration::from_millis(10));
    }
    for v in &mut vozes {
        v.parar();
        unsafe { waveOutClose(v.saida) };
    }
}

pub struct Som {
    manda: Sender<Tipo>,
    fim: Receiver<()>,
    pub ligado: bool,
    ultimo: Option<Instant>,
    /// Quantos já foram pedidos, para saber se uma ação já fez o seu som.
    pub pedidos: usize,
}

impl Som {
    pub fn novo(ligado: bool) -> Som {
        let ((manda, recebe), (acabou, fim)) = (channel(), channel());
        std::thread::spawn(move || {
            tocador(recebe);
            let _ = acabou.send(());
        });
        Som { manda, fim, ligado, ultimo: None, pedidos: 0 }
    }

    pub fn tocar(&mut self, t: Tipo) {
        // O mouse passando logo depois de outro som só faria barulho.
        if t == Tipo::Passar && self.ultimo.is_some_and(|u| u.elapsed() < Duration::from_millis(45)) {
            return;
        }
        self.pedidos += 1;
        if self.ligado {
            self.ultimo = Some(Instant::now());
            let _ = self.manda.send(t);
        }
    }

    /// Deixa o último som acabar antes de o programa sair, mas nunca prende o programa.
    pub fn terminar(self) {
        drop(self.manda);
        let _ = self.fim.recv_timeout(Duration::from_millis(1500));
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn sons_limpos_curtos_e_baixos() {
        for (i, t) in TODOS.into_iter().enumerate() {
            assert_eq!(t as usize, i);
            let v = criar(t);
            let pico = v.iter().map(|x| x.unsigned_abs()).max().unwrap();
            assert!((1500..=11000).contains(&pico), "{t:?} pico {pico}");
            // Começo ou fim fora do zero faria um estalo.
            assert!(v[0].abs() < 200 && v[v.len() - 1].abs() < 200, "{t:?} estala");
            assert!(v.len() as f32 / TAXA < 0.8, "{t:?} longo");
        }
    }
}