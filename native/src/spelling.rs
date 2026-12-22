//! Whether a name in Cyrillic and one in Latin letters are one person's.
//! KinoPub names people in Russian, TMDB lists most of them in Latin letters
//! only. Those sound differently in every language, so each may stand for
//! several Cyrillic ones, some of them at a price; two spellings are of one
//! name if one turns into the other cheaply. Tried on 1500 names of 450
//! titles of all countries: four of five are found (most of the others have
//! quite another name there), none is taken for somebody else.

use std::sync::OnceLock;

/// Latin letters and what stands for them in Cyrillic, simpler as `cyrillic`
/// makes it; after `|` at the price of one.
const SOUNDS: &str = "
a: а е|о и еи; aa: а; ai: е аи еи|а; ay: е аи еи|а; au: о ау|а; aw: о ау; ae: е ае; aue: ауе; aud: о ауд
ault: о; aux: о; aya: а аиа
b: б|п в
c: к с ц|ч г дж; ch: ч ш х к чх|дж кх г; cques: к; ck: к; cz: ч ц; cs: ч; ci: ч си ци чи; cch: к
d: д|т дз дж; dj: дж; dz: дз; dzh: дж; dh: д дх
e: е|и а о; ee: и|е; ea: и е иа еа|а о; eau: о; ei: еи аи е и; ey: еи аи и е; eu: е у еу ои и|о; em: ем ам
en: ен ан; eo: о е ео; eoi: уа; er: ер а|е; ew: у еу
f: ф|в
g: г дж ж|х к и; gh: г х|ф; gn: н гн; gl: л гл; gu: г гу гв
h: х г
i: и аи|е а; ia: иа а; ie: и е ие; igh: аи; ij: еи аи
j: дж и ж х ч чж цз дз|з ц; ja: а иа джа жа; je: е ие дже же; jean: жан джин; ji: цз дзи; jo: о ио у е джо жо
ju: у иу джу жу ху
k: к|г кх х; kh: х|к кх; kn: н кн
l: л|р; ll: л и ли
m: м|н; michael: маикл михаел мишел
n: н|м нг; ng: нг н
o: о|у а оу е; oe: е у о ое; oo: у|о; oa: о оа; ou: у оу ау|о а; ough: о ау оу а у; ouis: уи уис
ow: оу ау о ов; oi: уа ои; oy: ои уаи уа
p: п|б пх; ph: ф|п пх в
q: к ц|чх г; qu: к кв ку; ques: к
r: р ж|л; rz: ж ш рз
s: с з|ш ж ц; sia: сиа са ша; sh: ш с|сх; sch: ш ск сх; shch: ш сч; sz: ш с; szcz: ш шч; sc: ск ш с; sci: ш; sean: шон син
sj: ш; stl: сл
t: т|ц ч д тх; th: т с з ф|д тх; ti: ти т ш ц; ts: ц тс; tz: ц тц; tch: ч; tsch: ч
u: у а|и о в е; ue: у уе е; ugh: у; ui: уи у аи и; ung: он ун анг унг
v: в ф|б
w: в у; wh: у в х уе; wr: р
x: кс с|х ш з
y: и аи|е у; ya: а иа; ye: е ие; yeo: е ио о; yo: е ио о; yoo: у; young: ион ен ан; yu: у иу о ио е
z: з ц с дз|цз ж; zh: ж чж|ш
";
/// Ukrainian first names, which KinoPub has in Russian: at the price of one.
const UKRAINIAN: &str = "andrii: |андреи; danylo: |данила данил; dmytro: |дмитри; hryhorii: |григори
kateryna: |екатерина; mykhailo: |михаил; mykola: |николаи; oleksandr: |александр; oleksii: |алексеи; olena: |елена
pavlo: |павел; petro: |петр; serhii: |сергеи; tetiana: |татиана; vasyl: |васили; volodymyr: |владимир
yevhen: |евгени";

const VOWELS: &str = "аеиоу";

/// The parts of a name that say nothing about whose it is.
const RANKS: [&str; 6] = ["Jr", "Sr", "II", "III", "мл", "ст"];

/// How far two names are from each other, in thousandths of a price for each
/// letter; none: they are not of one person. The family name may come first
/// or last, and one of the names may have a middle one more.
pub fn distance(cyr: &str, lat: &str) -> Option<u32> {
    let apart = |c: char| c.is_whitespace() || "-‐–.".contains(c);
    let part = |w: &&str| !RANKS.contains(w);
    let a: Vec<Vec<char>> = cyr.split(apart).filter(part).map(cyrillic).filter(|w| !w.is_empty()).collect();
    let b: Vec<Vec<u8>> = lat.split(apart).filter(part).map(latin).filter(|w| !w.is_empty()).collect();
    if a.is_empty() || b.is_empty() {
        return None;
    }
    let letters = a.iter().map(Vec::len).sum::<usize>() as u32;
    // The parts of a name are written together or apart.
    let whole = price(&b.concat(), &a.concat(), letters / 7);
    let same = |a: &Vec<char>, b: &Vec<u8>| price(b, a, allowed(a.len()));
    let by_words = if a.len() == b.len() {
        let turned =
            |by: usize| a.iter().enumerate().map(|(i, a)| same(a, &b[(i + by) % b.len()])).sum::<Option<u32>>();
        (0..b.len()).filter_map(turned).min()
    } else if a.len() < b.len() {
        with_more(&a, &b, &same)
    } else {
        with_more(&b, &a, &|b, a| same(a, b))
    };
    whole.into_iter().chain(by_words).min().map(|p| p * 1000 / letters)
}

/// How much the spelling of a word of so many letters may cost.
fn allowed(letters: usize) -> u32 {
    match letters {
        0..=3 => 0,
        4..=5 => 1,
        6..=7 => 2,
        _ => 3,
    }
}

/// Word by word in their order, where `long` has one or two more: whole names
/// or initials, never the first word nor a syllable of a name.
fn with_more<S, L>(short: &[S], long: &[Vec<L>], same: &dyn Fn(&S, &Vec<L>) -> Option<u32>) -> Option<u32> {
    fn rest<S, L>(short: &[S], long: &[Vec<L>], same: &dyn Fn(&S, &Vec<L>) -> Option<u32>) -> Option<u32> {
        let Some(word) = long.first() else { return short.is_empty().then_some(0) };
        let taken = short.first().and_then(|s| Some(same(s, word)? + rest(&short[1..], &long[1..], same)?));
        let extra = long.len() > short.len() && !(2..4).contains(&word.len());
        let passed = if extra { rest(short, &long[1..], same).map(|p| p + 1) } else { None };
        taken.into_iter().chain(passed).min()
    }
    if short.len() < 2 || long.len() - short.len() > 2 {
        return None;
    }
    Some(same(&short[0], &long[0])? + rest(&short[1..], &long[1..], same)?)
}

/// What it costs to read `lat` as `cyr`, if not more than `limit`.
fn price(lat: &[u8], cyr: &[char], limit: u32) -> Option<u32> {
    let (n, m) = (lat.len(), cyr.len());
    let table = sounds();
    // The least price of reading so many letters of one as so many of the other.
    let mut best = vec![limit + 1; (n + 1) * (m + 1)];
    best[0] = 0;
    for i in 0..=n {
        for j in 0..=m {
            let so_far = best[i * (m + 1) + j];
            if so_far > limit {
                continue;
            }
            let mut to = |i: usize, j: usize, price: u32| {
                let cell = &mut best[i * (m + 1) + j];
                *cell = (*cell).min(so_far + price);
            };
            // A Cyrillic letter nothing stands for.
            if j < m {
                to(i, j + 1, if VOWELS.contains(cyr[j]) { 2 } else { 3 });
            }
            if i == n {
                continue;
            }
            // A Latin letter that is not heard.
            to(i + 1, j, silent(&lat[i..]) + u32::from(i == 0 && lat[0] == b'h'));
            // Gilles, Louis.
            if lat[i..] == *b"es" {
                to(n, j, 0);
            }
            // One for another.
            if j < m {
                let vowels = b"aeiouy".contains(&lat[i]) && VOWELS.contains(cyr[j]);
                to(i + 1, j + 1, if vowels { 1 } else { 4 });
            }
            for (letters, all) in &table[usize::from(lat[i] - b'a')] {
                if lat[i..].starts_with(letters) {
                    for (price, sound) in all.iter().filter(|s| cyr[j..].starts_with(&s.1)) {
                        to(i + letters.len(), j + sound.len(), *price);
                    }
                }
            }
        }
    }
    Some(best[n * (m + 1) + m]).filter(|p| *p <= limit)
}

/// The price of not hearing the first of these letters, the end of a word.
fn silent(rest: &[u8]) -> u32 {
    match rest {
        b"e" | [b'h', ..] => 0,
        b"t" | b"d" | b"s" | b"x" | b"z" | b"p" | b"l" => 1,
        [b'e' | b'y' | b'w' | b'i' | b'u' | b'r', ..] => 1,
        [b'a' | b'o', ..] => 2,
        _ => 3,
    }
}

/// A run of Latin letters and the sounds it may be, each with its price.
type Sounds = (&'static [u8], Vec<(u32, Vec<char>)>);

/// Both tables by the first letter.
fn sounds() -> &'static [Vec<Sounds>; 26] {
    static TABLE: OnceLock<[Vec<Sounds>; 26]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table: [Vec<Sounds>; 26] = std::array::from_fn(|_| Vec::new());
        let entries = [SOUNDS, UKRAINIAN].into_iter().flat_map(|t| t.split(['\n', ';']));
        for (letters, all) in entries.filter_map(|e| e.trim().split_once(':')) {
            let priced = all
                .split('|')
                .zip(0..)
                .flat_map(|(some, price)| some.split_whitespace().map(move |sound| (price, sound.chars().collect())));
            table[usize::from(letters.as_bytes()[0] - b'a')].push((letters.as_bytes(), priced.collect()));
        }
        table
    })
}

/// The letters of a word made simpler, double ones once: а is also я, е also
/// ё, э and є, и also ы, й, і and ї, у also ю.
fn cyrillic(word: &str) -> Vec<char> {
    let mut out: Vec<char> = Vec::with_capacity(word.len() / 2);
    let mut letters = word.chars().flat_map(char::to_lowercase).peekable();
    while let Some(c) = letters.next() {
        let c = match c {
            // Heard before a vowel: «Пьер», «Бьёрн».
            'ь' | 'ъ' | '’' | '\'' if letters.peek().is_some_and(|n| "еёэєиіїоуюяа".contains(*n)) => {
                'и'
            }
            'ь' | 'ъ' => continue,
            'я' => 'а',
            'ё' | 'э' | 'є' => 'е',
            'ы' | 'і' | 'ї' | 'й' => 'и',
            'ю' | 'ў' => 'у',
            'щ' => 'ш',
            'ґ' => 'г',
            'а'..='ш' => c,
            _ => continue,
        };
        if out.last() != Some(&c) {
            out.push(c);
        }
    }
    out
}

/// Letters with marks, and how they are read.
const MARKED: [(&str, &str); 29] = [
    ("àáâãāăạảấầẩẫậắằẳẵặǎ", "a"),
    ("ą", "on"),
    ("äæ", "ae"),
    ("å", "o"),
    ("ç", "c"),
    ("čć", "ch"),
    ("ďđð", "d"),
    ("èéêëēĕėěẹẻẽếềểễệ", "e"),
    ("ę", "en"),
    ("ğģ", "g"),
    ("ħ", "h"),
    ("ìíîïĩīĭįıỉịǐ", "i"),
    ("ķ", "k"),
    ("ĺļľł", "l"),
    ("ñńņňŋ", "n"),
    ("òóôõōŏőơọỏốồổỗộớờởỡợǒ", "o"),
    ("öøœ", "oe"),
    ("ŕŗ", "r"),
    ("ř", "rz"),
    ("śŝšşș", "sh"),
    ("ß", "ss"),
    ("ţťŧț", "t"),
    ("þ", "th"),
    ("ùúûũūŭůűųưụủứừửữựǔ", "u"),
    ("ü", "ue"),
    ("ŵ", "w"),
    ("ýÿŷỳỵỷỹ", "y"),
    ("źż", "z"),
    ("ž", "zh"),
];

/// The plain letters of a word; double consonants, which sound as one, once.
fn latin(word: &str) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(word.len());
    for c in word.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_lowercase() {
            out.push(c as u8);
        } else if let Some((_, plain)) = MARKED.iter().find(|m| m.0.contains(c)) {
            out.extend(plain.bytes());
        }
    }
    out.dedup_by(|a, b| a == b && !b"eiloy".contains(a));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_known_in_the_spelling_of_any_language() {
        for (cyr, lat) in [
            ("Сюзанна Уайт", "Susannah White"),
            ("Майкл Крофт", "Michael Croft"),
            ("Жиль Лефевр", "Gilles Lefèvre"),
            ("Жак Рено", "Jacques Renaud"),
            ("Ежи Щепаньский", "Jerzy Szczepański"),
            ("Бьёрн Йоханссон", "Björn Johansson"),
            ("Бьорн Юханссон", "Björn Johansson"),
            ("Хуан Хименес", "Juan Jiménez"),
            ("Юрген Шмидт", "Jürgen Schmidt"),
            ("Мехмет Шахин", "Mehmet Şahin"),
            ("Пётр Шевчук", "Petro Shevchuk"),
            ("Дар’я Щербак", "Daria Shcherbak"),
            ("Шан Уильямс", "Siân Williams"),
            ("Рейчел Херд-Уайт", "Rachel Hurd-White"),
            ("Пак Сон-хун", "Park Sung-hoon"),
            ("Танака Кэндзи", "Kenji Tanaka"),
            ("Ли Сяо Лун", "Li Xiaolong"),
        ] {
            assert!(distance(cyr, lat).is_some(), "{cyr} = {lat}");
        }
    }

    #[test]
    fn one_may_have_a_middle_name_more() {
        assert!(distance("Джон Смит", "John E. Smith").is_some());
        assert!(distance("Джон Эдвард Смит", "John Smith").is_some());
        assert!(distance("Хуан Мартин", "Juan Martín García").is_some());
        assert_eq!(distance("Джон Смит", "John Smith Jr."), distance("Джон Смит", "John Smith"));
        // Not the first one, and not a syllable.
        assert_eq!(distance("Эдвард Смит", "John Edward Smith"), None);
        assert_eq!(distance("Ли Джон-вон", "Li Jun"), None);
    }

    #[test]
    fn others_are_not_taken_for_them() {
        for (cyr, lat) in [
            ("Анна Смит", "Emma Smith"),
            ("Джон Смит", "Joan Smithson"),
            ("Ким Со-ён", "Kim Ji-woo"),
            ("Кирилл Белов", "Kira Belova"),
            ("Иван Петров", "Ivan Pavlov"),
            ("Мэри", "Mary Smith"),
            ("Eminem", "Eminem"),
            ("", "John Smith"),
        ] {
            assert_eq!(distance(cyr, lat), None, "{cyr} ≠ {lat}");
        }
        // The nearer of two.
        assert!(distance("Анна Белова", "Anna Belova") < distance("Анна Белова", "Anna Belov"));
    }

    #[test]
    fn the_tables_are_whole() {
        let table = sounds();
        let many = table.iter().map(Vec::len).sum::<usize>();
        assert_eq!(many, SOUNDS.matches(':').count() + UKRAINIAN.matches(':').count());
        assert!(table.iter().all(|letter| !letter.is_empty()), "every letter sounds somehow");
        for (letters, all) in table.iter().flatten() {
            assert!(!all.is_empty(), "{letters:?}");
            for (_, sound) in all {
                let simple = cyrillic(&sound.iter().collect::<String>());
                assert_eq!(simple, *sound, "{letters:?} as the letters are after `cyrillic`");
            }
        }
    }
}
