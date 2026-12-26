//! A janela do Windows para escolher um arquivo ou uma pasta (`IFileOpenDialog`).

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Com::*;
use windows_sys::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows_sys::Win32::UI::Shell::{SHCreateItemFromParsingName, SIGDN_FILESYSPATH};
use windows_sys::core::GUID;

use crate::largo;

const DIALOGO: GUID = GUID::from_u128(0xdc1c5a9c_e88a_4dde_a5a1_60f82a20aef7);
const I_DIALOGO: GUID = GUID::from_u128(0xd57c7288_d4ad_4768_be02_9d969532d960);
const I_ITEM: GUID = GUID::from_u128(0x43826d1e_e718_42ee_bc55_a1e261c37bfe);

const PASTAS: u32 = 0x20;
const SO_ARQUIVOS: u32 = 0x40;
/// O AppData é uma pasta oculta, e é lá que vários projetos guardam o save.
const MOSTRA_OCULTOS: u32 = 0x1000_0000;

/// Um objeto COM que se solta sozinho. Os métodos são chamados pela posição na tabela.
struct Com(*mut c_void);

impl Com {
    unsafe fn metodo(&self, i: usize) -> *const c_void {
        unsafe { *(*self.0.cast::<*const *const c_void>()).add(i) }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        unsafe {
            let solta: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(self.metodo(2));
            solta(self.0);
        }
    }
}

type Com1<T> = unsafe extern "system" fn(*mut c_void, T) -> i32;
type Com2<A, B> = unsafe extern "system" fn(*mut c_void, A, B) -> i32;

/// Abre a janela e espera. `inicio` é a pasta em que ela começa.
pub fn escolher(dona: HWND, titulo: &str, pasta: bool, inicio: Option<&Path>) -> Option<PathBuf> {
    unsafe {
        CoInitializeEx(null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
        let mut p = null_mut();
        if CoCreateInstance(&DIALOGO, null_mut(), CLSCTX_INPROC_SERVER, &I_DIALOGO, &mut p) < 0 {
            return None;
        }
        let d = Com(p);
        let opcoes: Com1<u32> = std::mem::transmute(d.metodo(9));
        opcoes(d.0, SO_ARQUIVOS | MOSTRA_OCULTOS | if pasta { PASTAS } else { 0 });
        let nomeia: Com1<*const u16> = std::mem::transmute(d.metodo(17));
        nomeia(d.0, largo(titulo).as_ptr());
        if !pasta {
            let (nome, tipo) = (largo("Programas (*.exe)"), largo("*.exe"));
            let filtro = COMDLG_FILTERSPEC { pszName: nome.as_ptr(), pszSpec: tipo.as_ptr() };
            let tipos: Com2<u32, *const COMDLG_FILTERSPEC> = std::mem::transmute(d.metodo(4));
            tipos(d.0, 1, &filtro);
        }
        if let Some(i) = inicio.filter(|i| i.is_dir()) {
            let mut item = null_mut();
            if SHCreateItemFromParsingName(largo(i).as_ptr(), null_mut(), &I_ITEM, &mut item) >= 0 {
                let item = Com(item);
                let comeca: Com1<*mut c_void> = std::mem::transmute(d.metodo(12));
                comeca(d.0, item.0);
            }
        }
        let mostra: Com1<HWND> = std::mem::transmute(d.metodo(3));
        if mostra(d.0, dona) < 0 {
            return None;
        }
        let mut item = null_mut();
        let resultado: Com1<*mut *mut c_void> = std::mem::transmute(d.metodo(20));
        if resultado(d.0, &mut item) < 0 {
            return None;
        }
        let item = Com(item);
        let mut texto: *mut u16 = null_mut();
        let caminho: Com2<i32, *mut *mut u16> = std::mem::transmute(item.metodo(5));
        if caminho(item.0, SIGDN_FILESYSPATH, &mut texto) < 0 {
            return None;
        }
        let n = (0..).take_while(|i| *texto.add(*i) != 0).count();
        let fora = String::from_utf16_lossy(std::slice::from_raw_parts(texto, n));
        CoTaskMemFree(texto.cast());
        Some(fora.into())
    }
}
