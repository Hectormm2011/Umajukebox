//! De japonés a letras latinas, para poder cantar las letras. Los kanji se leen según las palabras de
//! alrededor, así que hay que partir la frase como lo haría un diccionario: el de aquí es IPADIC
//! (`japones/`), reducido, y la partición es la de menor coste, como en MeCab.

use std::{collections::HashMap, io::Read};

static DATOS: &[u8] = include_bytes!("../japones/ipadic.bin");
const LADO: usize = 1316;
/// La clase de palabra de las que no están en el diccionario: un nombre cualquiera.
const NOMBRE: u16 = 1285;

#[derive(Clone, Copy, PartialEq)]
enum Union {
    Suelta,
    /// Va pegada a la de antes: «hashit-te».
    Detras,
    /// Va pegada a la que sigue.
    Delante,
    Particula,
}

struct Entrada {
    izq: u16,
    der: u16,
    coste: i16,
    union: Union,
    /// En katakana; vacía si se lee como se escribe.
    lectura: Box<str>,
}

/// Ocupa unos 40 MB: se abre para una letra y se suelta.
pub struct Diccionario {
    matriz: Vec<i16>,
    palabras: HashMap<Box<str>, Vec<Entrada>>,
    /// La palabra más larga, en letras.
    larga: usize,
}

struct Trozo {
    kana: String,
    union: Union,
}

pub fn es_japones(s: &str) -> bool {
    s.chars().any(|c| matches!(c, '\u{3041}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '々'))
}

/// Hay letras escritas con los signos de los «radicales», idénticos a la vista a los kanji de verdad.
const RADICALES: &str = "一丨丶丿乙亅二亠人儿入八冂冖冫几凵刀力勹匕匚匸十卜卩厂厶又口囗土士夂夊夕大女子宀寸小尢尸屮山巛工己巾干幺广廴廾弋弓彐彡彳心戈戶手支攴文斗斤方无日曰月木欠止歹殳毋比毛氏气水火爪父爻爿片牙牛犬玄玉瓜瓦甘生用田疋疒癶白皮皿目矛矢石示禸禾穴立竹米糸缶网羊羽老而耒耳聿肉臣自至臼舌舛舟艮色艸虍虫血行衣襾見角言谷豆豕豸貝赤走足身車辛辰辵邑酉釆里金長門阜隶隹雨靑非面革韋韭音頁風飛食首香馬骨高髟鬥鬯鬲鬼魚鳥鹵鹿麥麻黃黍黑黹黽鼎鼓鼠鼻齊齒龍龜龠";

pub fn sin_radicales(s: &str) -> String {
    s.chars().map(|c| if matches!(c, '\u{2f00}'..='\u{2fd5}') { RADICALES.chars().nth(c as usize - 0x2f00).unwrap() } else { c }).collect()
}

/// Kanji que el diccionario solo trae dentro de palabras y en las letras salen solos: «爆アゲ».
const SUELTOS: [(char, &str); 10] = [
    ('爆', "バク"), ('撃', "ゲキ"), ('突', "トツ"), ('推', "オシ"), ('笑', "ワライ"), ('麗', "レイ"), ('暴', "ボウ"), ('咲', "サキ"), ('燃', "モエ"), ('恵', "メグミ"),
];

fn a_katakana(s: &str) -> String {
    s.chars().map(|c| if matches!(c, 'ぁ'..='ゖ') { char::from_u32(c as u32 + 96).unwrap() } else { c }).collect()
}

fn es_kanji(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{9fff}' | '々')
}

fn es_kata(c: char) -> bool {
    matches!(c, 'ァ'..='ヺ' | 'ー')
}

impl Diccionario {
    pub fn abrir() -> Self {
        let mut b = vec![];
        flate2::read::ZlibDecoder::new(DATOS).read_to_end(&mut b).expect("el diccionario va dentro del programa");
        let mut resto = &b[..];
        let mut parte = || {
            let n = u32::from_le_bytes(resto[..4].try_into().unwrap()) as usize;
            let r = &resto[4..4 + n];
            resto = &resto[4 + n..];
            r
        };
        let (matriz, clases, textos, cuales, costes, lecturas) = (parte(), parte(), parte(), parte(), parte(), parte());
        let u16_de = |d: &[u8], i: usize| u16::from_le_bytes([d[i * 2], d[i * 2 + 1]]);
        let matriz = (0..matriz.len() / 2).map(|i| u16_de(matriz, i) as i16).collect();
        let (mut palabras, mut larga) = (HashMap::<Box<str>, Vec<Entrada>>::new(), 0);
        let (mut a, mut l, mut antes) = (0, 0, vec![]);
        for i in 0..cuales.len() / 2 {
            antes.truncate(textos[a] as usize);
            let n = textos[a + 1] as usize;
            antes.extend(&textos[a + 2..a + 2 + n]);
            a += 2 + n;
            let n = lecturas[l] as usize;
            let lectura: String = lecturas[l + 1..l + 1 + n].iter().map(|&c| char::from_u32(0x30A0 + c as u32).unwrap()).collect();
            l += 1 + n;
            let c = u16_de(cuales, i) as usize * 3;
            let union = [Union::Suelta, Union::Detras, Union::Delante, Union::Particula][u16_de(clases, c + 2) as usize];
            let texto = std::str::from_utf8(&antes).unwrap();
            larga = larga.max(texto.chars().count());
            palabras.entry(texto.into()).or_default().push(Entrada {
                izq: u16_de(clases, c),
                der: u16_de(clases, c + 1),
                coste: u16_de(costes, i) as i16,
                union,
                lectura: lectura.into(),
            });
        }
        Self { matriz, palabras, larga }
    }

    /// Parte un trozo solo de letras japonesas en palabras, con su lectura.
    fn partir(&self, s: &str) -> Vec<Trozo> {
        struct Nodo {
            der: u16,
            total: i32,
            antes: usize,
            desde: usize,
            trozo: Trozo,
        }
        let c: Vec<char> = s.chars().collect();
        // Los que acaban en cada sitio.
        let mut hasta: Vec<Vec<Nodo>> = (0..=c.len()).map(|_| vec![]).collect();
        hasta[0].push(Nodo { der: 0, total: 0, antes: 0, desde: 0, trozo: Trozo { kana: String::new(), union: Union::Suelta } });
        for i in 0..c.len() {
            if hasta[i].is_empty() {
                continue;
            }
            let mejor = |izq: u16| {
                let coste = |n: &Nodo| n.total + self.matriz[n.der as usize + LADO * izq as usize] as i32;
                hasta[i].iter().enumerate().map(|(k, n)| (coste(n), k)).min().unwrap()
            };
            let mut nuevos = vec![];
            let mut texto = String::new();
            for j in i..c.len().min(i + self.larga) {
                texto.push(c[j]);
                for e in self.palabras.get(texto.as_str()).into_iter().flatten() {
                    let (total, antes) = mejor(e.izq);
                    let kana = match e.union {
                        Union::Particula if texto == "は" => "ワ".into(),
                        Union::Particula if texto == "へ" => "エ".into(),
                        Union::Particula if texto == "を" => "オ".into(),
                        _ if e.lectura.is_empty() => a_katakana(&texto),
                        _ => e.lectura.to_string(),
                    };
                    nuevos.push((j + 1, Nodo { der: e.der, total: total + e.coste as i32, antes, desde: i, trozo: Trozo { kana, union: e.union } }));
                }
            }
            // Por si no está: el katakana seguido es una palabra; lo demás, letra a letra.
            let n = if es_kata(c[i]) { c[i..].iter().take_while(|x| es_kata(**x)).count() } else { 1 };
            let (total, antes) = mejor(NOMBRE);
            let kana = SUELTOS.iter().find(|x| x.0 == c[i]).map_or_else(|| a_katakana(&c[i..i + n].iter().collect::<String>()), |x| x.1.into());
            let trozo = Trozo { kana, union: Union::Suelta };
            nuevos.push((i + n, Nodo { der: NOMBRE, total: total + if es_kata(c[i]) { 9500 } else { 13000 }, antes, desde: i, trozo }));
            for (j, n) in nuevos {
                hasta[j].push(n);
            }
        }
        let fin = |n: &Nodo| n.total + self.matriz[n.der as usize] as i32;
        let (mut i, mut r) = (c.len(), vec![]);
        let mut k = hasta[i].iter().enumerate().min_by_key(|(_, n)| fin(n)).map_or(0, |x| x.0);
        while i > 0 {
            let n = hasta[i].swap_remove(k);
            (i, k) = (n.desde, n.antes);
            r.push(n.trozo);
        }
        r.reverse();
        r
    }

    /// La frase en letras latinas. Lo que ya lo estaba se queda igual.
    /// `[palabra]<lectura>` es una palabra a la que la letra le da una lectura distinta de la suya.
    pub fn romaji(&self, s: &str) -> String {
        let mut palabras: Vec<String> = vec![]; // en kana o tal cual
        let mut pegar = false;
        let mut resto = s;
        while let Some(c) = resto.chars().next() {
            let japones = |c: char| es_kanji(c) || matches!(c, '\u{3041}'..='\u{3096}') || es_kata(c);
            if let Some((_, lectura, tras)) = con_lectura(resto) {
                palabras.push(a_katakana(lectura));
                resto = tras;
                pegar = false;
            } else if japones(c) {
                let n = resto.find(|c| !japones(c)).unwrap_or(resto.len());
                for t in self.partir(&resto[..n]) {
                    // Ni una vocal pequeña ni una raya empiezan palabra: «ふぉー» puede venir partido.
                    let sigue = palabras.last().is_some_and(|p| p.ends_with('ッ')) || t.kana.starts_with(['ァ', 'ィ', 'ゥ', 'ェ', 'ォ', 'ャ', 'ュ', 'ョ', 'ー']);
                    match palabras.last_mut() {
                        Some(p) if pegar || (t.union == Union::Detras || sigue) && p.ends_with(es_kata) => p.push_str(&t.kana),
                        _ => palabras.push(t.kana),
                    }
                    pegar = t.union == Union::Delante;
                }
                resto = &resto[n..];
            } else {
                let n = resto.find(|c: char| japones(c) || c == '[' && !resto.starts_with('[')).unwrap_or(resto.len()).max(c.len_utf8());
                let t = llano(&resto[..n]);
                // Los signos van con lo de antes; lo que abre, con lo de después.
                if let Some(p) = palabras.last_mut()
                    && t.starts_with([',', '.', '!', '?', ')', '\'', '"', '~', '-', '…', ':', ';'])
                {
                    p.push_str(&t);
                } else if !t.trim().is_empty() {
                    palabras.push(t.trim().into());
                }
                pegar = t.ends_with(['(', '"', '\'']) && !t.ends_with(' ');
                resto = &resto[n..];
            }
        }
        let r: Vec<String> = palabras.iter().map(|p| latinas(p)).collect();
        r.join(" ").split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

/// `[palabra]<lectura>` al principio: la palabra, la lectura y lo que sigue.
fn con_lectura(s: &str) -> Option<(&str, &str, &str)> {
    let (palabra, resto) = s.strip_prefix('[')?.split_once("]<")?;
    let (lectura, resto) = resto.split_once('>')?;
    (!palabra.contains(['[', ']', '<']) && lectura.chars().count() < 20).then_some((palabra, lectura, resto))
}

/// Lo que se ve de una letra: sin las lecturas que lleva apuntadas.
pub fn sin_lecturas(s: &str) -> String {
    let (mut r, mut resto) = (String::new(), s);
    while let Some(c) = resto.chars().next() {
        if let Some((palabra, _, tras)) = con_lectura(resto) {
            r.push_str(palabra);
            resto = tras;
        } else {
            r.push(c);
            resto = &resto[c.len_utf8()..];
        }
    }
    r
}

/// Los signos japoneses, con los nuestros.
fn llano(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '　' | '・' => ' ',
            '、' => ',',
            '。' => '.',
            '「' | '」' | '『' | '』' | '“' | '”' => '"',
            '〜' | '～' => '~',
            '’' => '\'',
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap(),
            _ => c,
        })
        .collect()
}

/// Una palabra en katakana, en romaji Hepburn y escribiendo las vocales largas como en kana: «toukyou».
fn latinas(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let (mut r, mut i, mut doble) = (String::new(), 0, false);
    while i < c.len() {
        let par: Option<&str> = c.get(i + 1).and_then(|d| {
            Some(match (c[i], d) {
                ('キ', 'ャ') => "kya", ('キ', 'ュ') => "kyu", ('キ', 'ョ') => "kyo",
                ('ギ', 'ャ') => "gya", ('ギ', 'ュ') => "gyu", ('ギ', 'ョ') => "gyo",
                ('シ', 'ャ') => "sha", ('シ', 'ュ') => "shu", ('シ', 'ョ') => "sho", ('シ', 'ェ') => "she",
                ('ジ', 'ャ') => "ja", ('ジ', 'ュ') => "ju", ('ジ', 'ョ') => "jo", ('ジ', 'ェ') => "je",
                ('チ', 'ャ') => "cha", ('チ', 'ュ') => "chu", ('チ', 'ョ') => "cho", ('チ', 'ェ') => "che",
                ('ニ', 'ャ') => "nya", ('ニ', 'ュ') => "nyu", ('ニ', 'ョ') => "nyo",
                ('ヒ', 'ャ') => "hya", ('ヒ', 'ュ') => "hyu", ('ヒ', 'ョ') => "hyo",
                ('ビ', 'ャ') => "bya", ('ビ', 'ュ') => "byu", ('ビ', 'ョ') => "byo",
                ('ピ', 'ャ') => "pya", ('ピ', 'ュ') => "pyu", ('ピ', 'ョ') => "pyo",
                ('ミ', 'ャ') => "mya", ('ミ', 'ュ') => "myu", ('ミ', 'ョ') => "myo",
                ('リ', 'ャ') => "rya", ('リ', 'ュ') => "ryu", ('リ', 'ョ') => "ryo",
                ('フ', 'ァ') => "fa", ('フ', 'ィ') => "fi", ('フ', 'ェ') => "fe", ('フ', 'ォ') => "fo",
                ('イ', 'ェ') => "ye", ('ウ', 'ィ') => "wi", ('ウ', 'ェ') => "we", ('ウ', 'ォ') => "wo",
                ('ヴ', 'ァ') => "va", ('ヴ', 'ィ') => "vi", ('ヴ', 'ェ') => "ve", ('ヴ', 'ォ') => "vo",
                ('テ', 'ィ') => "ti", ('デ', 'ィ') => "di", ('ト', 'ゥ') => "tu", ('ド', 'ゥ') => "du", ('デ', 'ュ') => "dyu",
                ('ツ', 'ァ') => "tsa", ('ツ', 'ェ') => "tse", ('ツ', 'ォ') => "tso",
                _ => return None,
            })
        });
        let una = match c[i] {
            'ア' | 'ァ' => "a", 'イ' | 'ィ' => "i", 'ウ' | 'ゥ' => "u", 'エ' | 'ェ' => "e", 'オ' | 'ォ' => "o",
            'カ' | 'ヵ' => "ka", 'キ' => "ki", 'ク' => "ku", 'ケ' | 'ヶ' => "ke", 'コ' => "ko",
            'ガ' => "ga", 'ギ' => "gi", 'グ' => "gu", 'ゲ' => "ge", 'ゴ' => "go",
            'サ' => "sa", 'シ' => "shi", 'ス' => "su", 'セ' => "se", 'ソ' => "so",
            'ザ' => "za", 'ジ' | 'ヂ' => "ji", 'ズ' | 'ヅ' => "zu", 'ゼ' => "ze", 'ゾ' => "zo",
            'タ' => "ta", 'チ' => "chi", 'ツ' => "tsu", 'テ' => "te", 'ト' => "to", 'ダ' => "da", 'デ' => "de", 'ド' => "do",
            'ナ' => "na", 'ニ' => "ni", 'ヌ' => "nu", 'ネ' => "ne", 'ノ' => "no",
            'ハ' => "ha", 'ヒ' => "hi", 'フ' => "fu", 'ヘ' => "he", 'ホ' => "ho",
            'バ' => "ba", 'ビ' => "bi", 'ブ' => "bu", 'ベ' => "be", 'ボ' => "bo",
            'パ' => "pa", 'ピ' => "pi", 'プ' => "pu", 'ペ' => "pe", 'ポ' => "po",
            'マ' => "ma", 'ミ' => "mi", 'ム' => "mu", 'メ' => "me", 'モ' => "mo",
            'ヤ' | 'ャ' => "ya", 'ユ' | 'ュ' => "yu", 'ヨ' | 'ョ' => "yo",
            'ラ' => "ra", 'リ' => "ri", 'ル' => "ru", 'レ' => "re", 'ロ' => "ro",
            'ワ' | 'ヮ' => "wa", 'ヰ' => "i", 'ヱ' => "e", 'ヲ' => "o", 'ヴ' => "vu", 'ン' => "n",
            _ => "",
        };
        match c[i] {
            'ッ' => doble = true,
            'ー' => {
                if let Some(v) = r.chars().last().filter(|v| "aeiou".contains(*v)) {
                    r.push(v);
                }
            }
            _ if par.is_none() && una.is_empty() => r.push(c[i]),
            _ => {
                let t = par.unwrap_or(una);
                if std::mem::take(&mut doble)
                    && let Some(x) = t.chars().next().filter(|x| !"aeiou".contains(*x))
                {
                    r.push(if x == 'c' { 't' } else { x });
                }
                // «kon'ya», para no leer «ko-nya».
                if i > 0 && c[i - 1] == 'ン' && t.starts_with(['a', 'e', 'i', 'o', 'u', 'y']) {
                    r.push('\'');
                }
                r.push_str(t);
                i += par.is_some() as usize;
            }
        }
        i += 1;
    }
    r
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn se_lee_bien() {
        let d = Diccionario::abrir();
        for (a, b) in [
            ("東京は今日も雨です。", "toukyou wa kyou mo amedesu."),
            ("明日も走っている", "ashita mo hashitte iru"),
            ("私の名前を呼んで！", "watashi no namae o yonde!"),
            ("[決意]<おもい>を胸に", "omoi o mune ni"),
            ("学校へ行こう", "gakkou e ikou"),
            ("今夜、パーティー", "kon'ya, paatii"),
            ("Let's go 未来へ", "Let's go mirai e"),
            ("(もっと)ずっと", "(motto) zutto"),
            ("自己肯定感爆アゲ", "jiko kouteikan baku age"),
            ("すりーふぉー", "surii foo"),
            ("(いぇい)", "(ye i)"),
            ("Only latin", "Only latin"),
        ] {
            assert_eq!(d.romaji(a), b, "{a}");
        }
        assert_eq!(d.romaji(&sin_radicales("ずっと\u{2f6c}指していた")), "zutto mezashite ita");
        assert_eq!(sin_lecturas("[決意]<おもい>を[x] <y>"), "決意を[x] <y>");
    }
}
