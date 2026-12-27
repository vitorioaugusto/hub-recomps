//! A roda: geometria, o que está sob o mouse e o desenho.

use std::f32::consts::{PI, TAU};

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, point};
use tiny_skia::*;

use crate::saves::{Lote, MAXIMO, Projeto, Save, duracao, quando};

pub const LADO: f32 = 860.0;
const C: f32 = LADO / 2.0;
const DENTRO: f32 = 210.0;
const FORA: f32 = 396.0;
const MIOLO: f32 = 197.0;
pub const ICONE: f32 = 84.0;

type Cor = [u8; 3];
const BRANCO: Cor = [246, 242, 250];
const CINZA: Cor = [178, 170, 192];
const MENTA: Cor = [122, 240, 196];
const ALERTA: Cor = [255, 184, 92];
const ESCURO: Cor = [16, 12, 22];

#[derive(Clone, Debug, PartialEq)]
pub enum Estado {
    Abrir,
    De,
    Para(usize),
    Confirmar(usize, usize),
    Copiando(usize, usize),
    /// Confirmar a cópia do save mais recente para todos.
    Todos(Lote),
    /// Copiando para todos; o número é quantos já acabaram.
    CopiandoTodos(Lote, usize),
    Aviso { titulo: String, texto: String, bom: bool },
    /// Escolher qual projeto editar: quantos há na lista e se o som está ligado.
    Lista(usize, bool),
    Editar(Box<Rascunho>),
    /// Enquanto a lista está vazia: a página, de 0 a 2.
    Tutorial(usize),
}

/// As páginas do tutorial: título, texto e o botão que segue adiante.
const PAGINAS: [(&str, &str, &str); 3] = [
    ("Bem-vindo ao Hub de Recomps", "Todos os seus recomps numa roda só: aponte para um e clique para abrir.", "Começar"),
    ("Leve o save junto", "A roda mostra quem tem o save mais recente e copia de um para o outro. O antigo sempre vai para o backup.", "Próximo"),
    ("Adicione o primeiro", "Escolha o .exe que abre o recomp, ou arraste ele para cá. O hub procura a pasta de saves sozinho.", "Escolher o .exe"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Rascunho {
    /// O lugar na lista; nenhum se é um projeto novo.
    pub lugar: Option<usize>,
    pub p: Projeto,
    pub save: Option<Save>,
    pub recado: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Alvo {
    Nada,
    Fatia(usize),
    Botao(usize),
}

pub struct Fontes {
    pub normal: FontVec,
    pub forte: FontVec,
}

pub struct Cena<'a> {
    pub projetos: &'a [Projeto],
    pub saves: &'a [Option<Save>],
    pub icones: &'a [Option<Pixmap>],
    /// Quanto cada fatia já se destacou, de 0 a 1.
    pub realce: &'a [f32],
    pub estado: &'a Estado,
    pub alvo: Alvo,
    /// Quanto a roda já abriu, de 0 a 1.
    pub abertura: f32,
}

struct Botao {
    texto: String,
    x: f32,
    y: f32,
    l: f32,
    a: f32,
    cheio: bool,
}

fn botoes(estado: &Estado) -> Vec<Botao> {
    let b = |texto: &str, x, y, l, cheio| Botao { texto: texto.into(), x: C + x - l / 2.0, y, l, a: 42.0, cheio };
    match estado {
        Estado::Abrir => vec![
            b("Copiar save", 0.0, 474.0, 168.0, true),
            b("Fechar", 66.0, 524.0, 96.0, false),
            b("Editar lista", -52.0, 524.0, 122.0, false),
        ],
        Estado::De => vec![b("Mais recente para todos", 0.0, 466.0, 238.0, true), b("Cancelar", 0.0, 518.0, 130.0, false)],
        Estado::Para(_) => vec![b("Cancelar", 0.0, 500.0, 130.0, false)],
        Estado::Confirmar(..) | Estado::Todos(_) => {
            vec![b("Copiar", -72.0, 506.0, 132.0, true), b("Cancelar", 72.0, 506.0, 132.0, false)]
        }
        Estado::Copiando(..) | Estado::CopiandoTodos(..) => vec![],
        Estado::Aviso { .. } => vec![b("OK", 0.0, 512.0, 120.0, true)],
        Estado::Tutorial(i) => vec![
            b(PAGINAS[*i].2, 0.0, 484.0, 172.0, true),
            b(if *i == 0 { "Fechar" } else { "Voltar" }, 0.0, 532.0, 110.0, false),
        ],
        Estado::Lista(n, som) => {
            let som = if *som { "Som: ligado" } else { "Som: desligado" };
            let mut v = vec![b("Voltar", -76.0, 524.0, 100.0, false), b(som, 52.0, 524.0, 150.0, false)];
            if *n < MAXIMO {
                v.push(b("Adicionar novo", 0.0, 474.0, 176.0, true));
            }
            v
        }
        Estado::Editar(r) => {
            let exe = r.p.exe.file_name().unwrap_or_default().to_string_lossy();
            let saves = match (&r.p.dados, &r.save) {
                (None, _) => "Escolher pasta dos saves".into(),
                (_, None) => "Saves: pasta sem save ainda".into(),
                (_, Some(s)) => format!("Saves: último {}", quando(s.hora)),
            };
            let mut v = vec![
                b("Salvar", -72.0, 482.0, 132.0, true),
                b("Cancelar", 72.0, 482.0, 132.0, false),
                b(&format!("Programa: {exe}"), 0.0, 346.0, 322.0, true),
                b(&saves, 0.0, 396.0, 334.0, true),
            ];
            if r.lugar.is_some() {
                v.push(b("Tirar da lista", 0.0, 530.0, 140.0, false));
            }
            v
        }
    }
}

/// Se a fatia pode ser escolhida no estado atual.
pub fn vale(i: usize, projetos: &[Projeto], saves: &[Option<Save>], estado: &Estado) -> bool {
    match estado {
        Estado::Abrir | Estado::Lista(..) => true,
        Estado::De => saves[i].is_some(),
        Estado::Para(de) => i != *de && projetos[i].dados.is_some(),
        _ => false,
    }
}

/// O que está no ponto (em unidades da roda). Como na roda do jogo, vale a direção do mouse.
pub fn alvo(x: f32, y: f32, projetos: &[Projeto], saves: &[Option<Save>], estado: &Estado) -> Alvo {
    for (i, b) in botoes(estado).iter().enumerate() {
        if x >= b.x && x <= b.x + b.l && y >= b.y && y <= b.y + b.a {
            return Alvo::Botao(i);
        }
    }
    let (dx, dy) = (x - C, y - C);
    if dx.hypot(dy) < MIOLO || projetos.is_empty() {
        return Alvo::Nada;
    }
    let passo = TAU / projetos.len() as f32;
    let i = ((dy.atan2(dx) + PI / 2.0 + passo / 2.0).rem_euclid(TAU) / passo) as usize % projetos.len();
    if vale(i, projetos, saves, estado) { Alvo::Fatia(i) } else { Alvo::Nada }
}

/// Quem tem o save mais novo. Uma cópia tem a mesma hora, então pode ser mais de um.
pub fn mais_novos(saves: &[Option<Save>]) -> Vec<usize> {
    let topo = saves.iter().flatten().map(|s| s.hora).max();
    (0..saves.len()).filter(|i| topo.is_some() && saves[*i].as_ref().map(|s| s.hora) == topo).collect()
}

/// Junta nomes como numa frase: `A, B e C`.
pub fn juntar(nomes: &[&str]) -> String {
    match nomes {
        [] => String::new(),
        [so] => (*so).into(),
        [antes @ .., fim] => format!("{} e {fim}", antes.join(", ")),
    }
}

/// Quem fica de fora de um lote, com o motivo de cada um.
pub fn de_fora(l: &Lote, projetos: &[Projeto]) -> String {
    let cada: Vec<_> = l.fora.iter().map(|(i, m)| format!("{} ({m})", projetos[*i].nome)).collect();
    juntar(&cada.iter().map(String::as_str).collect::<Vec<_>>())
}

struct Tela<'a> {
    pm: &'a mut Pixmap,
    f: &'a Fontes,
    s: f32,
}

impl Tela<'_> {
    fn t(&self) -> Transform {
        Transform::from_scale(self.s, self.s)
    }

    fn cheio(&mut self, p: &Path, cor: Cor, a: f32) {
        let mut tinta = Paint { anti_alias: true, ..Default::default() };
        tinta.set_color(cor_a(cor, a));
        let t = self.t();
        self.pm.fill_path(p, &tinta, FillRule::Winding, t, None);
    }

    fn quente(&mut self, p: &Path, a: f32) {
        let pontos = vec![GradientStop::new(0.0, cor_a([255, 74, 150], a)), GradientStop::new(1.0, cor_a([255, 160, 84], a))];
        let (de, ate) = (Point::from_xy(C - FORA, C - FORA), Point::from_xy(C + FORA, C + FORA));
        let Some(shader) = LinearGradient::new(de, ate, pontos, SpreadMode::Pad, Transform::identity()) else { return };
        let t = self.t();
        self.pm.fill_path(p, &Paint { shader, anti_alias: true, ..Default::default() }, FillRule::Winding, t, None);
    }

    fn largura(&self, texto: &str, tam: f32, forte: bool) -> f32 {
        let f = if forte { &self.f.forte } else { &self.f.normal };
        let f = f.as_scaled(PxScale::from(tam * 1.33));
        let ids: Vec<_> = texto.chars().map(|c| f.glyph_id(c)).collect();
        ids.iter().map(|g| f.h_advance(*g)).sum::<f32>() + ids.windows(2).map(|p| f.kern(p[0], p[1])).sum::<f32>()
    }

    /// Texto centrado em `x`, com a base em `y`; encolhe se passar de `max`.
    #[allow(clippy::too_many_arguments)]
    fn texto(&mut self, texto: &str, x: f32, y: f32, tam: f32, max: f32, forte: bool, cor: Cor, a: f32) {
        let l = self.largura(texto, tam, forte);
        let tam = if l > max { tam * max / l } else { tam };
        let x = (x - l.min(max) / 2.0) * self.s;
        let fonte = if forte { &self.f.forte } else { &self.f.normal };
        let f = fonte.as_scaled(PxScale::from(tam * 1.33 * self.s));
        let (w, h) = (self.pm.width() as i32, self.pm.height() as i32);
        let dados = self.pm.data_mut();
        let (mut x, mut antes) = (x, None);
        for c in texto.chars() {
            let id = f.glyph_id(c);
            if let Some(p) = antes {
                x += f.kern(p, id);
            }
            antes = Some(id);
            if let Some(g) = f.outline_glyph(id.with_scale_and_position(f.scale(), point(x, (y * self.s).round()))) {
                let b = g.px_bounds();
                g.draw(|gx, gy, cob| {
                    let (px, py) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                    if px < 0 || py < 0 || px >= w || py >= h {
                        return;
                    }
                    let k = (cob * a).clamp(0.0, 1.0);
                    let o = ((py * w + px) * 4) as usize;
                    for (j, alto) in [cor[0], cor[1], cor[2], 255].into_iter().enumerate() {
                        dados[o + j] = (alto as f32 * k + dados[o + j] as f32 * (1.0 - k)).round() as u8;
                    }
                });
            }
            x += f.h_advance(id);
        }
    }

    /// Como `paragrafo`, mas diminui a letra até caber na altura.
    fn encaixar(&mut self, texto: &str, y: f32, tam: f32, max: f32, altura: f32, cor: Cor) {
        let mut tam = tam;
        while tam > 9.0 && self.linhas(texto, tam, max) as f32 * tam * 1.45 > altura {
            tam -= 0.5;
        }
        self.paragrafo(texto, y, tam, max, cor);
    }

    fn linhas(&self, texto: &str, tam: f32, max: f32) -> usize {
        let (mut linha, mut n) = (String::new(), 1);
        for p in texto.split_whitespace() {
            let junta = if linha.is_empty() { p.to_owned() } else { format!("{linha} {p}") };
            if !linha.is_empty() && self.largura(&junta, tam, false) > max {
                n += 1;
                linha = p.to_owned();
            } else {
                linha = junta;
            }
        }
        n
    }

    /// Texto em várias linhas; devolve onde a próxima linha ficaria.
    fn paragrafo(&mut self, texto: &str, y: f32, tam: f32, max: f32, cor: Cor) -> f32 {
        let (mut linha, mut y) = (String::new(), y);
        for p in texto.split_whitespace() {
            let junta = if linha.is_empty() { p.to_owned() } else { format!("{linha} {p}") };
            if !linha.is_empty() && self.largura(&junta, tam, false) > max {
                self.texto(&linha, C, y, tam, max, false, cor, 1.0);
                y += tam * 1.45;
                linha = p.to_owned();
            } else {
                linha = junta;
            }
        }
        self.texto(&linha, C, y, tam, max, false, cor, 1.0);
        y + tam * 1.45
    }
}

fn cor_a(c: Cor, a: f32) -> Color {
    Color::from_rgba(c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, a.clamp(0.0, 1.0)).unwrap()
}

/// Pedaço de anel entre dois raios, com folga reta de `folga` até os vizinhos.
fn anel(r0: f32, r1: f32, a0: f32, a1: f32, folga: f32) -> Option<Path> {
    let mut p = PathBuilder::new();
    let n = 48;
    for (r, vai) in [(r1, true), (r0, false)] {
        let d = folga / 2.0 / r;
        for k in 0..=n {
            let k = if vai { k } else { n - k } as f32 / n as f32;
            let a = a0 + d + (a1 - a0 - 2.0 * d) * k;
            let (x, y) = (C + r * a.cos(), C + r * a.sin());
            if p.is_empty() { p.move_to(x, y) } else { p.line_to(x, y) }
        }
    }
    p.close();
    p.finish()
}

fn pilula(x: f32, y: f32, l: f32, a: f32) -> Option<Path> {
    let (r, k) = (a / 2.0, a / 2.0 * 0.5523);
    let mut p = PathBuilder::new();
    p.move_to(x + r, y);
    p.line_to(x + l - r, y);
    p.cubic_to(x + l - r + k, y, x + l, y + r - k, x + l, y + r);
    p.cubic_to(x + l, y + r + k, x + l - r + k, y + a, x + l - r, y + a);
    p.line_to(x + r, y + a);
    p.cubic_to(x + r - k, y + a, x, y + r + k, x, y + r);
    p.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    p.close();
    p.finish()
}

pub fn desenhar(pm: &mut Pixmap, fontes: &Fontes, s: f32, c: &Cena) {
    pm.fill(Color::TRANSPARENT);
    let mut t = Tela { pm, f: fontes, s };
    let n = c.projetos.len();
    let passo = TAU / n.max(1) as f32;
    let novos = mais_novos(c.saves);
    let surge = (c.abertura * 1.8).min(1.0);

    // Sombra redonda atrás de tudo: separa a roda da tela e recebe os cliques das folgas.
    let sombra = vec![
        GradientStop::new(0.0, cor_a([6, 4, 10], 0.62 * surge)),
        GradientStop::new(0.9, cor_a([6, 4, 10], 0.5 * surge)),
        GradientStop::new(1.0, cor_a([6, 4, 10], 0.0)),
    ];
    let meio = Point::from_xy(C, C);
    if let (Some(shader), Some(p)) = (
        RadialGradient::new(meio, meio, C, sombra, SpreadMode::Pad, Transform::identity()),
        PathBuilder::from_circle(C, C, C),
    ) {
        let tr = t.t();
        t.pm.fill_path(&p, &Paint { shader, anti_alias: true, ..Default::default() }, FillRule::Winding, tr, None);
    }

    if let Estado::Tutorial(pagina) = c.estado {
        vazias(&mut t, *pagina, c.abertura);
    }
    for i in 0..n {
        // As fatias entram uma depois da outra, em volta do círculo.
        let bruto = ((c.abertura * 1.7 - 0.7 * i as f32 / n as f32).clamp(0.0, 1.0) - 1.0).powi(3) + 1.0;
        if bruto <= 0.0 {
            continue;
        }
        let k = c.realce[i];
        let escolhida = matches!(c.estado, Estado::Para(a) | Estado::Confirmar(a, _) | Estado::Copiando(a, _) if *a == i)
            || matches!(c.estado, Estado::Confirmar(_, b) | Estado::Copiando(_, b) if *b == i)
            || matches!(c.estado, Estado::Todos(l) | Estado::CopiandoTodos(l, _) if l.de == i || l.vai.contains(&i))
            || matches!(c.estado, Estado::Editar(r) if r.lugar == Some(i));
        let viva = escolhida || vale(i, c.projetos, c.saves, c.estado) || matches!(c.estado, Estado::Aviso { .. });
        let a = bruto * if viva { 1.0 } else { 0.32 };
        let raio = 0.84 + 0.16 * bruto;
        let meio = i as f32 * passo - PI / 2.0;
        let (a0, a1) = (meio - passo / 2.0, meio + passo / 2.0);
        let (r0, r1) = (DENTRO * raio, FORA * raio + 10.0 * k);

        let fundo = [(22.0 + 34.0 * k) as u8, (17.0 + 25.0 * k) as u8, (32.0 + 42.0 * k) as u8];
        if let Some(p) = anel(r0, r1, a0, a1, 7.0) {
            t.cheio(&p, fundo, 0.9 * bruto * if viva { 1.0 } else { 0.7 });
        }
        let brilho = if escolhida { 1.0 } else { k };
        if brilho > 0.01 {
            if let Some(p) = anel(r1 - 8.0, r1, a0, a1, 7.0) {
                t.quente(&p, brilho * bruto);
            }
        }

        let (rx, ry) = (C + 306.0 * raio * meio.cos(), C + 306.0 * raio * meio.sin());
        let topo = ry - 70.0;
        match &c.icones[i] {
            Some(ic) => {
                let e = ICONE / ic.width() as f32 * (1.0 + 0.08 * k) * s;
                let lado = ic.width() as f32 * e;
                let tr = Transform::from_row(e, 0.0, 0.0, e, rx * s - lado / 2.0, (topo + ICONE / 2.0) * s - lado / 2.0);
                let pt = PixmapPaint { opacity: a, quality: FilterQuality::Bilinear, ..Default::default() };
                t.pm.draw_pixmap(0, 0, ic.as_ref(), &pt, tr, None);
            }
            None => {
                let letra: String = c.projetos[i].nome.chars().take(1).collect();
                t.texto(&letra, rx, topo + 68.0, 62.0, 90.0, true, CINZA, a);
            }
        }
        t.texto(&c.projetos[i].nome, rx, ry + 42.0, 18.0, 168.0, true, BRANCO, a);
        let hora = match &c.saves[i] {
            Some(s) => quando(s.hora),
            None => "sem save".into(),
        };
        if novos.contains(&i) {
            let l = t.largura(&hora, 14.0, true) + 24.0;
            if let Some(p) = pilula(rx - l / 2.0, ry + 52.0, l, 26.0) {
                t.cheio(&p, MENTA, a);
            }
            t.texto(&hora, rx, ry + 70.0, 14.0, 160.0, true, ESCURO, a);
        } else {
            t.texto(&hora, rx, ry + 69.0, 14.0, 160.0, false, CINZA, a);
        }
    }

    if let Some(p) = PathBuilder::from_circle(C, C, MIOLO * (0.7 + 0.3 * surge)) {
        t.cheio(&p, ESCURO, 0.93 * surge);
    }
    if c.abertura > 0.55 {
        miolo(&mut t, c, &novos);
    }
}

/// A roda do tutorial: lugares vazios, com os que a página explica em destaque.
fn vazias(t: &mut Tela, pagina: usize, abertura: f32) {
    const N: usize = 5;
    let passo = TAU / N as f32;
    for i in 0..N {
        let k = ((abertura * 1.7 - 0.7 * i as f32 / N as f32).clamp(0.0, 1.0) - 1.0).powi(3) + 1.0;
        let raio = 0.84 + 0.16 * k;
        let meio = i as f32 * passo - PI / 2.0;
        let (a0, a1) = (meio - passo / 2.0, meio + passo / 2.0);
        // Boas-vindas acendem a roda toda; a cópia, dois lados; adicionar, só o primeiro lugar.
        let acesa = pagina == 0 || i == 0 || (pagina == 1 && i == 1);
        if let Some(p) = anel(DENTRO * raio, FORA * raio, a0, a1, 7.0) {
            t.cheio(&p, [22, 17, 32], k * if acesa { 0.9 } else { 0.62 });
        }
        if acesa {
            if let Some(p) = anel(FORA * raio - 8.0, FORA * raio, a0, a1, 7.0) {
                t.quente(&p, k);
            }
        }
        let (x, y) = (C + 306.0 * raio * meio.cos(), C + 306.0 * raio * meio.sin());
        let a = k * if acesa { 1.0 } else { 0.35 };
        if pagina == 1 && acesa {
            t.texto(if i == 0 { "Save novo" } else { "Save antigo" }, x, y - 2.0, 18.0, 150.0, true, BRANCO, a);
            let (l, hora, cor) = if i == 0 { (104.0, "hoje, 02:11", ESCURO) } else { (120.0, "ontem, 23:10", CINZA) };
            if let Some(p) = pilula(x - l / 2.0, y + 10.0, l, 26.0).filter(|_| i == 0) {
                t.cheio(&p, MENTA, a);
            }
            t.texto(hora, x, y + 28.0, 14.0, 150.0, i == 0, cor, a);
        } else {
            for (l, h) in [(40.0, 6.0), (6.0, 40.0)] {
                if let Some(p) = Rect::from_xywh(x - l / 2.0, y - h / 2.0, l, h).map(PathBuilder::from_rect) {
                    t.cheio(&p, if acesa { BRANCO } else { CINZA }, a);
                }
            }
        }
    }
}

/// Corta o meio de um caminho comprido.
fn encurtar(texto: &str, max: usize) -> String {
    let letras: Vec<char> = texto.chars().collect();
    if letras.len() <= max {
        return texto.into();
    }
    let (a, b) = (max / 3, max - max / 3 - 1);
    letras[..a].iter().chain(&['…']).chain(&letras[letras.len() - b..]).collect()
}

fn miolo(t: &mut Tela, c: &Cena, novos: &[usize]) {
    let nome = |i: usize| c.projetos[i].nome.as_str();
    let hora = |i: usize| c.saves[i].as_ref().map_or("sem save".into(), |s| quando(s.hora));
    match c.estado {
        Estado::Abrir => {
            if let Alvo::Fatia(i) = c.alvo {
                t.texto("ABRIR", C, 344.0, 13.0, 200.0, true, CINZA, 1.0);
                t.texto(nome(i), C, 384.0, 28.0, 320.0, true, BRANCO, 1.0);
                match &c.saves[i] {
                    Some(s) => {
                        t.texto(&format!("Último save: {}", quando(s.hora)), C, 418.0, 16.0, 340.0, false, BRANCO, 1.0);
                        if novos.contains(&i) {
                            t.texto("É o mais recente", C, 446.0, 15.0, 340.0, true, MENTA, 1.0);
                        } else if let Some(m) = novos.first().and_then(|m| c.saves[*m].as_ref()) {
                            let d = format!("{} atrás do mais recente", duracao(m.hora - s.hora));
                            t.texto(&d, C, 446.0, 15.0, 350.0, false, CINZA, 1.0);
                        }
                    }
                    None => t.texto("Não achei save dele", C, 418.0, 16.0, 340.0, false, CINZA, 1.0),
                }
            } else if let Some(p) = novos.first() {
                t.texto("SAVE MAIS RECENTE", C, 344.0, 13.0, 240.0, true, MENTA, 1.0);
                let juntos = novos.iter().map(|i| nome(*i)).collect::<Vec<_>>().join(" e ");
                t.texto(&juntos, C, 384.0, 28.0, 330.0, true, BRANCO, 1.0);
                t.texto(&hora(*p), C, 418.0, 17.0, 340.0, false, BRANCO, 1.0);
                if novos.len() > 1 {
                    t.texto("Todos com o mesmo save", C, 446.0, 15.0, 340.0, false, CINZA, 1.0);
                }
            } else {
                t.texto("Escolha um para abrir", C, 400.0, 22.0, 320.0, true, BRANCO, 1.0);
            }
        }
        Estado::De => {
            t.texto("COPIAR SAVE", C, 338.0, 13.0, 200.0, true, CINZA, 1.0);
            t.texto("De qual?", C, 382.0, 32.0, 320.0, true, BRANCO, 1.0);
            let dica = if let Alvo::Fatia(i) = c.alvo { format!("{}: {}", nome(i), hora(i)) } else { "Clique em quem tem o save".into() };
            t.texto(&dica, C, 420.0, 16.0, 340.0, false, BRANCO, 1.0);
        }
        Estado::Para(de) => {
            t.texto(&format!("DE {}", nome(*de).to_uppercase()), C, 350.0, 13.0, 300.0, true, CINZA, 1.0);
            t.texto("Para qual?", C, 394.0, 32.0, 320.0, true, BRANCO, 1.0);
            let dica = if let Alvo::Fatia(i) = c.alvo { format!("{}: {}", nome(i), hora(i)) } else { "Clique em quem vai receber".into() };
            t.texto(&dica, C, 432.0, 16.0, 340.0, false, BRANCO, 1.0);
        }
        Estado::Confirmar(de, para) => {
            t.texto(nome(*de), C, 316.0, 23.0, 270.0, true, BRANCO, 1.0);
            t.texto(&hora(*de), C, 341.0, 15.0, 300.0, false, CINZA, 1.0);
            let mut seta = PathBuilder::new();
            seta.move_to(C - 11.0, 356.0);
            seta.line_to(C + 11.0, 356.0);
            seta.line_to(C, 370.0);
            seta.close();
            if let Some(p) = seta.finish() {
                t.quente(&p, 1.0);
            }
            t.texto(nome(*para), C, 400.0, 23.0, 330.0, true, BRANCO, 1.0);
            t.texto(&hora(*para), C, 425.0, 15.0, 330.0, false, CINZA, 1.0);
            match (&c.saves[*de], &c.saves[*para]) {
                (Some(a), Some(b)) if b.hora > a.hora => {
                    t.texto(&format!("Cuidado: o destino é {} mais novo", duracao(b.hora - a.hora)), C, 459.0, 15.0, 350.0, true, ALERTA, 1.0);
                }
                (Some(a), Some(b)) if b.hora == a.hora => {
                    t.texto("Os dois já têm o mesmo save", C, 459.0, 15.0, 350.0, true, MENTA, 1.0);
                }
                _ => t.texto("O save do destino será trocado", C, 459.0, 15.0, 350.0, false, BRANCO, 1.0),
            }
            t.texto("O atual vai para o backup antes", C, 484.0, 14.0, 340.0, false, CINZA, 1.0);
        }
        Estado::Copiando(de, para) => {
            t.texto("Copiando…", C, 412.0, 30.0, 320.0, true, BRANCO, 1.0);
            t.texto(&format!("{} para {}", nome(*de), nome(*para)), C, 450.0, 16.0, 340.0, false, CINZA, 1.0);
        }
        Estado::Todos(l) => {
            t.texto("COPIAR PARA TODOS", C, 286.0, 13.0, 220.0, true, CINZA, 1.0);
            t.texto(nome(l.de), C, 318.0, 23.0, 280.0, true, BRANCO, 1.0);
            t.texto(&format!("{}, o mais recente pela data", hora(l.de)), C, 342.0, 15.0, 320.0, false, MENTA, 1.0);
            let mut seta = PathBuilder::new();
            seta.move_to(C - 11.0, 355.0);
            seta.line_to(C + 11.0, 355.0);
            seta.line_to(C, 369.0);
            seta.close();
            if let Some(p) = seta.finish() {
                t.quente(&p, 1.0);
            }
            let vai = juntar(&l.vai.iter().map(|i| nome(*i)).collect::<Vec<_>>());
            t.encaixar(&vai, 395.0, 18.0, 350.0, 53.0, BRANCO);
            if !l.fora.is_empty() {
                t.encaixar(&format!("De fora: {}", de_fora(l, c.projetos)), 444.0, 13.5, 350.0, 40.0, CINZA);
            }
            t.texto("O atual de cada um vai para o backup antes", C, 490.0, 14.0, 340.0, false, CINZA, 1.0);
        }
        Estado::CopiandoTodos(l, feitos) => {
            let agora = l.vai[(*feitos).min(l.vai.len() - 1)];
            t.texto("Copiando…", C, 412.0, 30.0, 320.0, true, BRANCO, 1.0);
            t.texto(&format!("{} para {}", nome(l.de), nome(agora)), C, 450.0, 16.0, 340.0, false, CINZA, 1.0);
            t.texto(&format!("{} de {}", (feitos + 1).min(l.vai.len()), l.vai.len()), C, 478.0, 15.0, 340.0, true, MENTA, 1.0);
        }
        Estado::Aviso { titulo, texto, bom } => {
            t.texto(titulo, C, 340.0, 25.0, 300.0, true, if *bom { MENTA } else { ALERTA }, 1.0);
            t.encaixar(texto, 378.0, 16.0, 330.0, 130.0, BRANCO);
        }
        Estado::Tutorial(i) => {
            for k in 0..PAGINAS.len() {
                if let Some(p) = PathBuilder::from_circle(C + (k as f32 - 1.0) * 18.0, 306.0, 4.0) {
                    if k == *i { t.quente(&p, 1.0) } else { t.cheio(&p, [82, 72, 100], 1.0) }
                }
            }
            t.texto(PAGINAS[*i].0, C, 352.0, 25.0, 326.0, true, BRANCO, 1.0);
            t.paragrafo(PAGINAS[*i].1, 390.0, 16.0, 330.0, BRANCO);
        }
        Estado::Lista(n, _) => {
            t.texto("EDITAR LISTA", C, 344.0, 13.0, 200.0, true, CINZA, 1.0);
            let titulo = if let Alvo::Fatia(i) = c.alvo { nome(i) } else { "Qual você quer mudar?" };
            t.texto(titulo, C, 384.0, 26.0, 320.0, true, BRANCO, 1.0);
            let dica = if *n < MAXIMO { "Ou arraste um .exe para a roda" } else { "A roda já tem 8, que é o limite" };
            t.texto(dica, C, 420.0, 16.0, 340.0, false, CINZA, 1.0);
        }
        Estado::Editar(r) => {
            t.texto(if r.lugar.is_some() { "EDITAR" } else { "ADICIONAR" }, C, 278.0, 13.0, 200.0, true, CINZA, 1.0);
            if let Some(p) = pilula(C - 125.0, 290.0, 250.0, 42.0) {
                t.cheio(&p, [34, 27, 46], 1.0);
            }
            let l = t.largura(&r.p.nome, 19.0, true).min(214.0);
            t.texto(&r.p.nome, C, 318.0, 19.0, 214.0, true, BRANCO, 1.0);
            if let Some(p) = Rect::from_xywh(C + l / 2.0 + 3.0, 300.0, 2.0, 22.0).map(PathBuilder::from_rect) {
                t.quente(&p, 1.0);
            }
            let (texto, cor) = match (&r.p.dados, r.recado.is_empty()) {
                (_, false) => (r.recado.clone(), ALERTA),
                (Some(d), _) => (encurtar(&d.display().to_string(), 46), CINZA),
                (None, _) => ("Sem a pasta, o hub só abre o programa".into(), CINZA),
            };
            t.texto(&texto, C, 463.0, 14.0, 368.0, false, cor, 1.0);
        }
    }
    for (i, b) in botoes(c.estado).iter().enumerate() {
        let sobre = c.alvo == Alvo::Botao(i);
        let Some(p) = pilula(b.x, b.y, b.l, b.a) else { continue };
        let base = b.y + b.a / 2.0 + 6.0;
        if b.cheio && sobre {
            t.quente(&p, 1.0);
            t.texto(&b.texto, b.x + b.l / 2.0, base, 16.0, b.l - 24.0, true, ESCURO, 1.0);
        } else {
            if b.cheio || sobre {
                t.cheio(&p, if sobre { [70, 58, 88] } else { [52, 42, 68] }, 1.0);
            }
            t.texto(&b.texto, b.x + b.l / 2.0, base, 16.0, b.l - 24.0, b.cheio, BRANCO, 1.0);
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::saves::{agora, ler_ini};

    const MIN: u64 = 600_000_000;

    /// A lista de teste, ou a de `HUB_INI` para as fotos saírem com os ícones de verdade.
    fn lista() -> Vec<Projeto> {
        let outra = std::env::var_os("HUB_INI").and_then(|a| std::fs::read_to_string(a).ok());
        ler_ini(outra.as_deref().unwrap_or(include_str!("teste.ini")))
    }

    #[test]
    fn direcao_e_botoes() {
        let p = lista();
        let s: Vec<_> = (0..5).map(|i| (i < 4).then(|| Save { hora: 10 - i, slot: "S".into(), versao: 1 })).collect();
        assert_eq!(alvo(C, C - 300.0, &p, &s, &Estado::Abrir), Alvo::Fatia(0));
        assert_eq!(alvo(C + 290.0, C - 90.0, &p, &s, &Estado::Abrir), Alvo::Fatia(1));
        assert_eq!(alvo(C - 290.0, C - 90.0, &p, &s, &Estado::Abrir), Alvo::Fatia(4));
        assert_eq!(alvo(C - 290.0, C - 90.0, &p, &s, &Estado::De), Alvo::Nada);
        assert_eq!(alvo(C, C - 300.0, &p, &s, &Estado::Para(0)), Alvo::Nada);
        assert_eq!(alvo(C, 500.0, &p, &s, &Estado::Abrir), Alvo::Botao(0));
        assert_eq!(alvo(C, C - 100.0, &p, &s, &Estado::Abrir), Alvo::Nada);
        assert_eq!(alvo(C, 486.0, &p, &s, &Estado::De), Alvo::Botao(0));
        assert_eq!(alvo(C, 540.0, &p, &s, &Estado::De), Alvo::Botao(1));
        assert_eq!(juntar(&["A", "B", "C"]), "A, B e C");
        assert_eq!(juntar(&["A"]), "A");
        assert_eq!(mais_novos(&s), [0]);
        assert!(mais_novos(&[None, None]).is_empty());
    }

    /// Desenha cada tela em `HUB_FOTOS`, para conferir com os olhos.
    #[test]
    fn fotos() {
        let Some(pasta) = std::env::var_os("HUB_FOTOS") else { return };
        let fontes = crate::fontes().unwrap();
        let p = lista();
        let icones: Vec<_> = p.iter().map(|p| crate::icone(&p.exe, ICONE as i32 + 8)).collect();
        let h = agora();
        let s = |m: u64| Some(Save { hora: h - m * MIN, slot: "SARC0015".into(), versao: 1 });
        let saves = [s(120), s(120), s(255), s(4500), None];
        let sem = [None, None, None, None, None];
        let aviso = Estado::Aviso {
            titulo: "Feche o jogo primeiro".into(),
            texto: "O Tequila está aberto (tequila-native.exe). Copiar agora poderia estragar o save.".into(),
            bom: false,
        };
        let pronto = Estado::Aviso {
            titulo: "Save copiado".into(),
            texto: "O Darner agora tem o save de hoje, 02:11. O antigo dele está em backups, na pasta do hub.".into(),
            bom: true,
        };
        let l = Lote { de: 0, vai: vec![2, 3], fora: vec![(1, crate::saves::IGUAL), (4, crate::saves::SEM_PASTA)] };
        let cheio = Lote { de: 0, vai: vec![1, 2, 3, 5, 6], fora: vec![(4, crate::saves::SEM_PASTA), (7, crate::saves::ABERTO)] };
        let ok = crate::saldo(&p, &saves, &l, &[(2, Ok(3)), (3, Ok(3))]);
        let ruim = crate::saldo(&p, &saves, &l, &[(2, Ok(3)), (3, Err("O destino está em uso e ficou como era. Acesso negado. (os error 5)".into()))]);
        type Foto<'a> = (&'a str, Estado, Alvo, f32, &'a [Option<Save>]);
        let oito: Vec<Projeto> = (0..8).map(|i| p[i % 5].clone()).collect();
        let ed = |lugar: Option<usize>, i: usize, recado: &str| {
            Estado::Editar(Box::new(Rascunho { lugar, p: p[i].clone(), save: saves[i].clone(), recado: recado.into() }))
        };
        let telas: [Foto; 23] = [
            ("19-todos", Estado::Todos(l.clone()), Alvo::Botao(0), 1.0, &saves),
            ("20-copiando-todos", Estado::CopiandoTodos(l, 1), Alvo::Nada, 1.0, &saves),
            ("21-todos-ok", ok, Alvo::Nada, 1.0, &saves),
            ("22-todos-erro", ruim, Alvo::Nada, 1.0, &saves),
            ("23-todos-oito", Estado::Todos(cheio), Alvo::Nada, 1.0, &saves),
            ("16-tutorial", Estado::Tutorial(0), Alvo::Nada, 1.0, &[]),
            ("17-tutorial", Estado::Tutorial(1), Alvo::Nada, 1.0, &[]),
            ("18-tutorial", Estado::Tutorial(2), Alvo::Botao(0), 1.0, &[]),
            ("12-lista", Estado::Lista(5, true), Alvo::Fatia(3), 1.0, &saves),
            ("13-editar", ed(Some(1), 1, ""), Alvo::Botao(3), 1.0, &saves),
            ("14-novo", ed(None, 4, "Não achei saves do jogo nessa pasta"), Alvo::Nada, 1.0, &saves),
            ("15-oito", Estado::Lista(8, false), Alvo::Botao(1), 1.0, &saves),
            ("1-abrindo", Estado::Abrir, Alvo::Nada, 0.4, &saves),
            ("2-parada", Estado::Abrir, Alvo::Nada, 1.0, &saves),
            ("3-fatia", Estado::Abrir, Alvo::Fatia(2), 1.0, &saves),
            ("4-de", Estado::De, Alvo::Botao(0), 1.0, &saves),
            ("5-para", Estado::Para(0), Alvo::Fatia(3), 1.0, &saves),
            ("6-confirma", Estado::Confirmar(0, 2), Alvo::Botao(0), 1.0, &saves),
            ("7-cuidado", Estado::Confirmar(2, 0), Alvo::Nada, 1.0, &saves),
            ("8-copiando", Estado::Copiando(0, 2), Alvo::Nada, 1.0, &saves),
            ("9-erro", aviso, Alvo::Nada, 1.0, &saves),
            ("10-pronto", pronto, Alvo::Nada, 1.0, &saves),
            ("11-sem-save", Estado::Abrir, Alvo::Nada, 1.0, &sem),
        ];
        for (nome, estado, alvo, abertura, saves) in telas {
            let (p, saves, icones): (&[Projeto], Vec<_>, Vec<_>) = if nome.ends_with("oito") {
                (&oito, (0..8).map(|i| saves[i % 5].clone()).collect(), (0..8).map(|i| icones[i % 5].clone()).collect())
            } else if saves.is_empty() {
                (&[], vec![], vec![])
            } else {
                (&p, saves.to_vec(), icones.clone())
            };
            let realce: Vec<f32> = (0..p.len()).map(|i| if alvo == Alvo::Fatia(i) { 1.0 } else { 0.0 }).collect();
            let mut pm = Pixmap::new(LADO as u32, LADO as u32).unwrap();
            let c = Cena { projetos: p, saves: &saves, icones: &icones, realce: &realce, estado: &estado, alvo, abertura };
            desenhar(&mut pm, &fontes, 1.0, &c);
            pm.save_png(std::path::Path::new(&pasta).join(format!("{nome}.png"))).unwrap();
        }
    }
}
