//! Pure time, animation, solar and point-projection nodes. SPDX-License-Identifier: MIT OR Apache-2.0
//! Dates use numeric Unix seconds, vectors use Point; no wall clock, locale, OS timezone or I/O.
use crate::engine::{cancelled, finite_point, num};
use crate::model::{DataType, NodeKind as K, NodeSpec, Value, g, i, n};
use std::f64::consts::{PI, TAU};

const MIN_EPOCH: f64 = -62_135_596_800.;
const MAX_EPOCH: f64 = 253_402_300_799.;
const MAX_DURATION: f64 = 1e13;
const DAY: i64 = 86_400;

macro_rules! node_spec {
    ($label:literal, $category:literal, $description:literal, $keywords:literal, $out:expr, [$($input:expr),* $(,)?]) => {{
        static SPEC: NodeSpec = NodeSpec {
            label: $label,
            category: $category,
            description: $description,
            keywords: $keywords,
            inputs: &[$($input),*],
            output: $out,
        };
        Some(&SPEC)
    }};
}

pub fn spec(kind: K) -> Option<&'static NodeSpec> {
    match kind {
        K::DateFromYmd => node_spec!(
            "年月日から日付",
            "時間",
            "グレゴリオ暦の日付を1970-01-01からの0時の秒数で表します。",
            "date from y/m/d calendar",
            DataType::Number,
            [
                i("year", "年", 2026., 1., 9999.),
                i("month", "月", 3., 1., 12.),
                i("day", "日", 20., 1., 31.),
            ]
        ),
        K::DateFromYearDay => node_spec!(
            "年と通日から日付",
            "時間",
            "年と1始まりの通日を指定して日付を生成します。",
            "date from y/d ordinal",
            DataType::Number,
            [
                i("year", "年", 2026., 1., 9999.),
                i("day", "年内の日番号", 79., 1., 366.),
            ]
        ),
        K::DateDissect => node_spec!(
            "日付の分解",
            "時間",
            "UTC Unix秒を年月日の数値リスト（年、月、日）に分解します。",
            "dissect date year month day",
            DataType::Number,
            [n("utc", "UTC Unix秒", 0., MIN_EPOCH, MAX_EPOCH, 1.),]
        ),
        K::TimeFromHms => node_spec!(
            "時分秒から時刻",
            "時間",
            "同日の0時からの秒数を生成します。",
            "time from h/m/s clock",
            DataType::Number,
            [
                i("hour", "時", 12., 0., 23.),
                i("minute", "分", 0., 0., 59.),
                i("second", "秒", 0., 0., 59.),
            ]
        ),
        K::TimeDissect => node_spec!(
            "時刻の分解",
            "時間",
            "0時からの秒を時・分・秒の順のリストに分解します。",
            "dissect time hour minute second",
            DataType::Number,
            [n("clock", "0時からの秒", 43200., 0., 86399., 1.),]
        ),
        K::TimeFromHours => node_spec!(
            "時間を秒に変換",
            "時間",
            "時間単位の符号付き継続時間を秒に変換します。",
            "time from hours duration",
            DataType::Number,
            [n("hours", "時間", 1., -1e9, 1e9, 0.01),]
        ),
        K::TimeFromDays => node_spec!(
            "日数を秒に変換",
            "時間",
            "日単位の符号付き継続時間を秒に変換します。",
            "time from days duration",
            DataType::Number,
            [n("days", "日数", 1., -1e8, 1e8, 0.01),]
        ),
        K::CombineDateTime => node_spec!(
            "日付と時刻を結合",
            "時間",
            "ローカル日付・時刻とUTCとの差（分）からUTC Unix秒を作ります。日本は+540。",
            "combine date and time utc timezone",
            DataType::Number,
            [
                n("date", "日付（0時の秒）", 0., MIN_EPOCH, MAX_EPOCH, 86400.),
                n("clock", "0時からの秒", 43200., 0., 86399., 1.),
                i("utc_offset_minutes", "UTCとの差（分）", 540., -840., 840.),
            ]
        ),
        K::OffsetDateTime => node_spec!(
            "日時のオフセット",
            "時間",
            "UTC Unix秒に符号付き秒数を加算します。",
            "offset time datetime add subtract",
            DataType::Number,
            [
                n("utc", "UTC Unix秒", 0., MIN_EPOCH, MAX_EPOCH, 1.),
                n("seconds", "秒", 0., -MAX_DURATION, MAX_DURATION, 1.),
            ]
        ),
        K::ElapsedTime => node_spec!(
            "経過時間",
            "時間",
            "開始と終了のUTC Unix秒の差を秒で返します。",
            "elapsed duration difference",
            DataType::Number,
            [
                n("start", "開始UTC秒", 0., MIN_EPOCH, MAX_EPOCH, 1.),
                n("end", "終了UTC秒", 3600., MIN_EPOCH, MAX_EPOCH, 1.),
            ]
        ),
        K::FrameTime => node_spec!(
            "フレーム時刻",
            "時間",
            "フレーム番号とFPSから経過秒を計算。実時計に依存しません。",
            "frame time fixed timestep animation",
            DataType::Number,
            [
                i("frame", "フレーム番号", 0., 0., 1e9),
                n("fps", "FPS", 30., 0.001, 1000., 0.01),
            ]
        ),
        K::FramePulse => node_spec!(
            "周期フレームトリガー",
            "時間",
            "指定周期（フレーム）の倍数で1、それ以外で0。自動再評価は行いません。",
            "periodic trigger pulse timer deterministic",
            DataType::Number,
            [
                i("frame", "フレーム番号", 0., 0., 1e9),
                i("period", "周期（フレーム）", 30., 1., 1e9),
            ]
        ),
        K::AnimationEase => node_spec!(
            "イージング",
            "時間",
            "0:線形、1:Smoothstep、2:Smootherstep、3:二次イーズイン、4:二次イーズアウト。範囲外は端に固定。",
            "animation easing smoothstep interpolation",
            DataType::Number,
            [
                n("t", "補間率", 0.5, 0., 1., 0.01),
                i("mode", "補間方式 0〜4", 1., 0., 4.),
            ]
        ),
        K::AnimationKeyframe => node_spec!(
            "キーフレーム補間",
            "時間",
            "2つの数値キーフレームを指定時刻で補間します。区間外は端の値。",
            "animation keyframe timeline interpolation",
            DataType::Number,
            [
                n("start", "開始値", 0., -1e9, 1e9, 0.01),
                n("end", "終了値", 1., -1e9, 1e9, 0.01),
                n("time", "現在秒", 0.5, -1e9, 1e9, 0.01),
                n("start_time", "開始秒", 0., -1e9, 1e9, 0.01),
                n("end_time", "終了秒", 1., -1e9, 1e9, 0.01),
                i("mode", "補間方式 0〜4", 1., 0., 4.),
            ]
        ),
        K::MotionVelocity => node_spec!(
            "平均速度",
            "時間",
            "位置差を時間差で割った速度ベクトルです。",
            "motion velocity vector",
            DataType::Point,
            [
                g("start", "開始点", DataType::Point),
                g("end", "終了点", DataType::Point),
                n("dt", "時間差（秒）", 1., 0.000001, 1e9, 0.01),
            ]
        ),
        K::MotionAcceleration => node_spec!(
            "平均加速度",
            "時間",
            "速度ベクトルの差を時間差で割ります。",
            "motion acceleration vector",
            DataType::Point,
            [
                g("start", "開始速度", DataType::Point),
                g("end", "終了速度", DataType::Point),
                n("dt", "時間差（秒）", 1., 0.000001, 1e9, 0.01),
            ]
        ),
        K::MotionTrajectory => node_spec!(
            "等加速度の軌道点",
            "時間",
            "初期位置・速度・加速度から指定秒の軌道上の点を求めます。",
            "motion trajectory position ballistic",
            DataType::Point,
            [
                g("origin", "初期位置", DataType::Point),
                g("velocity", "初速度", DataType::Point),
                g("acceleration", "加速度", DataType::Point),
                n("time", "経過秒", 1., 0., 1e6, 0.01),
            ]
        ),
        K::SolarAzimuth => node_spec!(
            "太陽方位角",
            "日照",
            "太陽の幾何学的方位角（北0度、東90度）。近似計算。",
            "sunlight solar azimuth",
            DataType::Number,
            [
                n("utc", "UTC Unix秒", 0., MIN_EPOCH, MAX_EPOCH, 1.),
                n("latitude", "緯度（度）", 35.68, -90., 90., 0.01),
                n("longitude", "経度（東経＋）", 139.76, -180., 180., 0.01),
            ]
        ),
        K::SolarAltitude => node_spec!(
            "太陽高度",
            "日照",
            "太陽の幾何学的高度（度）。大気差・地形は未考慮。",
            "sunlight solar altitude elevation",
            DataType::Number,
            [
                n("utc", "UTC Unix秒", 0., MIN_EPOCH, MAX_EPOCH, 1.),
                n("latitude", "緯度（度）", 35.68, -90., 90., 0.01),
                n("longitude", "経度（東経＋）", 139.76, -180., 180., 0.01),
            ]
        ),
        K::SolarDirection => node_spec!(
            "太陽方向",
            "日照",
            "太陽への単位ベクトル。X東、Y北、Z上。近似計算。",
            "sunlight solar direction vector",
            DataType::Point,
            [
                n("utc", "UTC Unix秒", 0., MIN_EPOCH, MAX_EPOCH, 1.),
                n("latitude", "緯度（度）", 35.68, -90., 90., 0.01),
                n("longitude", "経度（東経＋）", 139.76, -180., 180., 0.01),
            ]
        ),
        K::SolarDailyPath => node_spec!(
            "太陽の日周軌道",
            "日照",
            "指定ローカル日の太陽方向を単位球上の点列として出力（地平線下も含む）。",
            "solar daily path trajectory",
            DataType::Point,
            [
                n("date", "日付（0時の秒）", 0., MIN_EPOCH, MAX_EPOCH, 86400.),
                i("utc_offset_minutes", "UTCとの差（分）", 540., -840., 840.),
                n("latitude", "緯度（度）", 35.68, -90., 90., 0.01),
                n("longitude", "経度（東経＋）", 139.76, -180., 180., 0.01),
                i("samples", "分割数", 96., 4., 720.),
            ]
        ),
        K::SolarAnalemma => node_spec!(
            "アナレンマ",
            "日照",
            "指定年の毎日同じローカル時刻における太陽方向の点列を生成。",
            "analemma annual sunlight",
            DataType::Point,
            [
                i("year", "年", 2026., 1., 9999.),
                n("clock", "0時からの秒", 43200., 0., 86399., 1.),
                i("utc_offset_minutes", "UTCとの差（分）", 540., -840., 840.),
                n("latitude", "緯度（度）", 35.68, -90., 90., 0.01),
                n("longitude", "経度（東経＋）", 139.76, -180., 180., 0.01),
            ]
        ),
        K::SolarDaylightHours => node_spec!(
            "幾何学的日照時間",
            "日照",
            "平坦な地平線で太陽中心が地平線より上にある近似時間。気象・建物・大気差は未考慮。",
            "daylight hours duration sunrise sunset",
            DataType::Number,
            [
                n("date", "日付（0時の秒）", 0., MIN_EPOCH, MAX_EPOCH, 86400.),
                i("utc_offset_minutes", "UTCとの差（分）", 540., -840., 840.),
                n("latitude", "緯度（度）", 35.68, -90., 90., 0.01),
                n("longitude", "経度（東経＋）", 139.76, -180., 180., 0.01),
            ]
        ),
        K::SolarShadowPoint => node_spec!(
            "日影の投影点",
            "日照",
            "太陽方向と水平面の高さを指定し点の影を投影します。太陽が地平線以下の場合はエラー。",
            "sun shadow point projection",
            DataType::Point,
            [
                g("point", "点", DataType::Point),
                g("sun", "太陽方向", DataType::Point),
                n("ground_z", "受光面Z", 0., -1e9, 1e9, 0.01),
            ]
        ),
        K::CameraDirection => node_spec!(
            "カメラ視線方向",
            "視点",
            "視点から注視点への単位ベクトルを返します。ビューポート設定は変更しません。",
            "camera look at direction view",
            DataType::Point,
            [
                g("eye", "視点", DataType::Point),
                g("target", "注視点", DataType::Point),
            ]
        ),
        K::CameraParallelPoint => node_spec!(
            "平行投影点",
            "視点",
            "視点・注視点・上方向から点をカメラ平面XYに投影します。",
            "parallel view projection point",
            DataType::Point,
            [
                g("point", "点", DataType::Point),
                g("eye", "視点", DataType::Point),
                g("target", "注視点", DataType::Point),
                g("up", "上方向ベクトル", DataType::Point),
            ]
        ),
        K::CameraPerspectivePoint => node_spec!(
            "透視投影点",
            "視点",
            "指定の垂直視野角と縦横比で点を正規化画面XYに投影。視点より後ろはエラー。",
            "perspective view fov projection point",
            DataType::Point,
            [
                g("point", "点", DataType::Point),
                g("eye", "視点", DataType::Point),
                g("target", "注視点", DataType::Point),
                g("up", "上方向ベクトル", DataType::Point),
                n("fov", "垂直視野角（度）", 60., 1., 179., 0.01),
                n("aspect", "幅/高さ", 1., 0.01, 100., 0.01),
            ]
        ),
        _ => None,
    }
}

pub fn is_kind(kind: K) -> bool {
    spec(kind).is_some()
}

fn bounded(x: f64, lo: f64, hi: f64) -> Result<f64, String> {
    if x.is_finite() && (lo..=hi).contains(&x) {
        Ok(x)
    } else {
        Err("入力が有効範囲外です。".into())
    }
}

fn integer(x: f64, lo: f64, hi: f64) -> Result<i64, String> {
    let x = bounded(x, lo, hi)?;
    if x.fract() == 0. {
        Ok(x as i64)
    } else {
        Err("整数を指定してください。".into())
    }
}

fn epoch(x: f64) -> Result<i64, String> {
    integer(x, MIN_EPOCH, MAX_EPOCH)
}

fn leap(y: i64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}

fn month_days(y: i64, m: i64) -> i64 {
    match m {
        2 if leap(y) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => 0,
    }
}

// Proleptic Gregorian civil-date conversion, with Euclidean division for dates before 1970.
fn civil_days(y: i64, m: i64, d: i64) -> Result<i64, String> {
    if !(1..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=month_days(y, m)).contains(&d) {
        return Err("実在する年月日を指定してください。".into());
    }
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Ok(era * 146_097 + doe - 719_468)
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (y + if m <= 2 { 1 } else { 0 }, m, d)
}

fn midnight(x: f64) -> Result<i64, String> {
    let x = epoch(x)?;
    if x.rem_euclid(DAY) == 0 {
        Ok(x)
    } else {
        Err("0時の日付を指定してください。".into())
    }
}

fn local_to_utc(date: i64, clock: i64, offset: i64) -> Result<i64, String> {
    epoch((date + clock - offset * 60) as f64)
}

fn nums(xs: &[f64]) -> Result<Vec<Value>, String> {
    if xs.iter().all(|x| x.is_finite()) {
        Ok(xs.iter().copied().map(Value::Number).collect())
    } else {
        Err("数値の計算結果が有限ではありません。".into())
    }
}

fn pt(a: &[&Value], index: usize) -> Result<[f64; 3], String> {
    match a.get(index).copied() {
        Some(Value::Point(p)) if finite_point(*p) => Ok(*p),
        _ => Err("有効な点またはベクトルを接続してください。".into()),
    }
}

fn out_point(p: [f64; 3]) -> Result<Vec<Value>, String> {
    if finite_point(p) {
        Ok(vec![Value::Point(p)])
    } else {
        Err("点またはベクトルの計算結果が範囲外です。".into())
    }
}

fn difference(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|j| a[j] - b[j])
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|j| a[j] * b[j]).sum()
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(v: [f64; 3]) -> Result<[f64; 3], String> {
    let length = dot(v, v).sqrt();
    if !length.is_finite() || length <= 1e-12 {
        return Err("長さが0の方向は指定できません。".into());
    }
    Ok(v.map(|x| x / length))
}

fn easing(t: f64, mode: i64) -> f64 {
    let t = t.clamp(0., 1.);
    match mode {
        1 => t * t * (3. - 2. * t),
        2 => t * t * t * (t * (6. * t - 15.) + 10.),
        3 => t * t,
        4 => t * (2. - t),
        _ => t,
    }
}

// NOAA fractional-year approximation; evaluate in UTC so the same instant is
// independent of which local offset was used to construct it. No refraction.
fn solar_terms(utc: i64) -> Result<(f64, f64, f64), String> {
    let days = utc.div_euclid(DAY);
    let (y, _, _) = civil_from_days(days);
    let ordinal = days - civil_days(y, 1, 1)?;
    let hour = utc.rem_euclid(DAY) as f64 / 3600.;
    let year_days = if leap(y) { 366. } else { 365. };
    let gamma = TAU / year_days * (ordinal as f64 + (hour - 12.) / 24.);
    let eq = 229.18
        * (0.000075 + 0.001868 * gamma.cos()
            - 0.032077 * gamma.sin()
            - 0.014615 * (2. * gamma).cos()
            - 0.040849 * (2. * gamma).sin());
    let decl = 0.006918 - 0.399912 * gamma.cos() + 0.070257 * gamma.sin()
        - 0.006758 * (2. * gamma).cos()
        + 0.000907 * (2. * gamma).sin()
        - 0.002697 * (3. * gamma).cos()
        + 0.00148 * (3. * gamma).sin();
    Ok((hour, eq, decl))
}

fn solar_direction(utc: i64, lat: f64, lon: f64) -> Result<[f64; 3], String> {
    let lat = bounded(lat, -90., 90.)?.to_radians();
    let lon = bounded(lon, -180., 180.)?;
    let (hour, eq, decl) = solar_terms(utc)?;
    let angle = ((hour * 60. + eq + 4. * lon).rem_euclid(1440.) / 4. - 180.).to_radians();
    // ENU coordinates; positive X east, Y north, Z up.
    let east = -decl.cos() * angle.sin();
    let north = lat.cos() * decl.sin() - lat.sin() * decl.cos() * angle.cos();
    let up = lat.sin() * decl.sin() + lat.cos() * decl.cos() * angle.cos();
    unit([east, north, up])
}

fn daylight(utc: i64, lat: f64) -> Result<f64, String> {
    let lat = bounded(lat, -90., 90.)?.to_radians();
    let (_, _, decl) = solar_terms(utc)?;
    let a = lat.sin() * decl.sin();
    let b = lat.cos() * decl.cos();
    if b.abs() < 1e-12 {
        return Ok(if a > 0. { 24. } else { 0. });
    }
    let c = -a / b;
    Ok(24. * c.clamp(-1., 1.).acos() / PI)
}

fn camera_coords(
    point: [f64; 3],
    eye: [f64; 3],
    target: [f64; 3],
    up: [f64; 3],
) -> Result<[f64; 3], String> {
    let forward = unit(difference(target, eye))?;
    let right = unit(cross(forward, unit(up)?))?;
    let up = cross(right, forward);
    let d = difference(point, eye);
    Ok([dot(d, right), dot(d, up), dot(d, forward)])
}

pub fn run(kind: K, a: &[&Value], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    let x = |j| num(a, j);
    let whole = |j, lo, hi| integer(x(j)?, lo, hi);
    let timestamp = |j| epoch(x(j)?);
    let clock = |j| whole(j, 0., 86_399.);
    let timezone = |j| whole(j, -840., 840.);
    let date = |j| midnight(x(j)?);
    let y = |j| whole(j, 1., 9999.);
    let scalar = |value| nums(&[value]);
    match kind {
        K::DateFromYmd => {
            scalar((civil_days(y(0)?, whole(1, 1., 12.)?, whole(2, 1., 31.)?)? * DAY) as f64)
        }
        K::DateFromYearDay => {
            let year = y(0)?;
            let day = whole(1, 1., if leap(year) { 366. } else { 365. })?;
            scalar(((civil_days(year, 1, 1)? + day - 1) * DAY) as f64)
        }
        K::DateDissect => {
            let (y, m, d) = civil_from_days(timestamp(0)?.div_euclid(DAY));
            nums(&[y as f64, m as f64, d as f64])
        }
        K::TimeFromHms => scalar(
            (whole(0, 0., 23.)? * 3600 + whole(1, 0., 59.)? * 60 + whole(2, 0., 59.)?) as f64,
        ),
        K::TimeDissect => {
            let s = clock(0)?;
            nums(&[(s / 3600) as f64, (s / 60 % 60) as f64, (s % 60) as f64])
        }
        K::TimeFromHours => scalar(bounded(x(0)? * 3600., -MAX_DURATION, MAX_DURATION)?),
        K::TimeFromDays => scalar(bounded(x(0)? * 86_400., -MAX_DURATION, MAX_DURATION)?),
        K::CombineDateTime => scalar(local_to_utc(date(0)?, clock(1)?, timezone(2)?)? as f64),
        K::OffsetDateTime => scalar(epoch(timestamp(0)? as f64 + x(1)?)? as f64),
        K::ElapsedTime => scalar((timestamp(1)? - timestamp(0)?) as f64),
        K::FrameTime => scalar(whole(0, 0., 1e9)? as f64 / bounded(x(1)?, 0.001, 1000.)?),
        K::FramePulse => scalar(if whole(0, 0., 1e9)? % whole(1, 1., 1e9)? == 0 {
            1.
        } else {
            0.
        }),
        K::AnimationEase => scalar(easing(x(0)?, whole(1, 0., 4.)?)),
        K::AnimationKeyframe => {
            let (start, end, now, t0, t1) = (x(0)?, x(1)?, x(2)?, x(3)?, x(4)?);
            let duration = t1 - t0;
            if !duration.is_finite() || duration <= 0. {
                return Err("終了時刻を開始時刻より後にしてください。".into());
            }
            let t = easing((now - t0) / duration, whole(5, 0., 4.)?);
            scalar(start * (1. - t) + end * t)
        }
        K::MotionVelocity | K::MotionAcceleration => {
            let dt = bounded(x(2)?, 1e-6, 1e9)?;
            out_point(difference(pt(a, 1)?, pt(a, 0)?).map(|v| v / dt))
        }
        K::MotionTrajectory => {
            let (p, v, acc) = (pt(a, 0)?, pt(a, 1)?, pt(a, 2)?);
            let t = bounded(x(3)?, 0., 1e6)?;
            out_point(std::array::from_fn(|j| {
                p[j] + v[j] * t + 0.5 * acc[j] * t * t
            }))
        }
        K::SolarAzimuth | K::SolarAltitude | K::SolarDirection => {
            let p = solar_direction(timestamp(0)?, x(1)?, x(2)?)?;
            match kind {
                K::SolarAzimuth => {
                    if p[0].hypot(p[1]) < 1e-12 {
                        return Err("天頂・天底で方位角は定義されません。".into());
                    }
                    scalar(p[0].atan2(p[1]).to_degrees().rem_euclid(360.))
                }
                K::SolarAltitude => scalar(p[2].clamp(-1., 1.).asin().to_degrees()),
                _ => out_point(p),
            }
        }
        K::SolarDailyPath | K::SolarAnalemma => {
            let (date, clock, offset, lat, lon, count, annual) = if kind == K::SolarDailyPath {
                (
                    date(0)?,
                    0,
                    timezone(1)?,
                    x(2)?,
                    x(3)?,
                    whole(4, 4., 720.)?,
                    false,
                )
            } else {
                let year = y(0)?;
                (
                    civil_days(year, 1, 1)? * DAY,
                    clock(1)?,
                    timezone(2)?,
                    x(3)?,
                    x(4)?,
                    if leap(year) { 366 } else { 365 },
                    true,
                )
            };
            let mut out = Vec::with_capacity(count as usize);
            for j in 0..count {
                cancelled(stop)?;
                let step = if annual { j * DAY } else { j * DAY / count };
                let utc = local_to_utc(date + step, clock, offset)?;
                out.push(Value::Point(solar_direction(utc, lat, lon)?));
            }
            Ok(out)
        }
        K::SolarDaylightHours => {
            bounded(x(3)?, -180., 180.)?;
            // Approximate declination at local civil noon, with explicit UTC offset.
            scalar(daylight(
                local_to_utc(date(0)?, 43_200, timezone(1)?)?,
                x(2)?,
            )?)
        }
        K::SolarShadowPoint => {
            let (p, sun) = (pt(a, 0)?, unit(pt(a, 1)?)?);
            let z = bounded(x(2)?, -1e9, 1e9)?;
            if sun[2] <= 1e-8 || p[2] < z {
                return Err("太陽が低すぎるか、点が受光面より下です。".into());
            }
            let t = (p[2] - z) / sun[2];
            out_point([p[0] - t * sun[0], p[1] - t * sun[1], z])
        }
        K::CameraDirection => out_point(unit(difference(pt(a, 1)?, pt(a, 0)?))?),
        K::CameraParallelPoint | K::CameraPerspectivePoint => {
            let [x0, y0, z] = camera_coords(pt(a, 0)?, pt(a, 1)?, pt(a, 2)?, pt(a, 3)?)?;
            if kind == K::CameraParallelPoint {
                return out_point([x0, y0, 0.]);
            }
            let fov = bounded(x(4)?, 1., 179.)?.to_radians();
            let aspect = bounded(x(5)?, 0.01, 100.)?;
            if z <= 1e-9 {
                return Err("透視投影には視点より前の点が必要です。".into());
            }
            let scale = z * (fov / 2.).tan();
            out_point([x0 / (scale * aspect), y0 / scale, 0.])
        }
        _ => Err("未対応の時間・視点ノードです。".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(kind: K, values: &[Value]) -> Result<Vec<Value>, String> {
        let args: Vec<_> = values.iter().collect();
        run(kind, &args, &|| false)
    }

    fn number(kind: K, xs: &[f64]) -> Result<f64, String> {
        let values: Vec<_> = xs.iter().copied().map(Value::Number).collect();
        call(kind, &values)?[0].number()
    }

    #[test]
    fn calendar_roundtrip_leap_and_bounds() {
        for date in [
            (1, 1, 1),
            (1900, 3, 1),
            (1969, 12, 31),
            (1970, 1, 1),
            (2000, 2, 29),
            (2026, 11, 29),
            (9999, 12, 31),
        ] {
            let days = civil_days(date.0, date.1, date.2).unwrap();
            assert_eq!(civil_from_days(days), date);
        }
        assert_eq!(civil_days(1970, 1, 1).unwrap(), 0);
        assert_eq!(civil_days(1, 1, 1).unwrap() * DAY, MIN_EPOCH as i64);
        assert_eq!(
            civil_days(9999, 12, 31).unwrap() * DAY + DAY - 1,
            MAX_EPOCH as i64
        );
        assert!(civil_days(1900, 2, 29).is_err());
        assert!(civil_days(2026, 4, 31).is_err());
        assert!(number(K::DateFromYearDay, &[2026., 366.]).is_err());
        assert!(number(K::TimeFromHms, &[24., 0., 0.]).is_err());
        assert!(number(K::DateFromYmd, &[2026.5, 1., 1.]).is_err());
    }

    #[test]
    fn time_offsets_and_animation_are_explicit() {
        assert_eq!(
            number(K::CombineDateTime, &[0., 32_400., 540.]).unwrap(),
            0.
        );
        assert_eq!(
            number(K::CombineDateTime, &[0., 0., 540.]).unwrap(),
            -32_400.
        );
        assert_eq!(number(K::ElapsedTime, &[60., -60.]).unwrap(), -120.);
        assert_eq!(number(K::FrameTime, &[90., 30.]).unwrap(), 3.);
        assert_eq!(number(K::FramePulse, &[60., 30.]).unwrap(), 1.);
        assert_eq!(number(K::FramePulse, &[61., 30.]).unwrap(), 0.);
        assert!(number(K::FrameTime, &[0., 0.]).is_err());
        assert!(number(K::FramePulse, &[0., 0.]).is_err());
        for mode in 0..=4 {
            assert_eq!(easing(0., mode), 0.);
            assert_eq!(easing(1., mode), 1.);
        }
        assert_eq!(
            number(K::AnimationKeyframe, &[0., 10., 0.5, 0., 1., 1.]).unwrap(),
            5.
        );
        assert!(number(K::AnimationKeyframe, &[0., 1., 0., 0., 0., 1.]).is_err());
    }

    #[test]
    fn solar_reference_seasons_and_clock_invariance() {
        let march = civil_days(2026, 3, 20).unwrap() * DAY;
        let equator_noon = solar_direction(march + 43_200, 0., 0.).unwrap();
        assert!(equator_noon[2] > 0.995);
        assert!((dot(equator_noon, equator_noon) - 1.).abs() < 1e-12);
        let june = civil_days(2026, 6, 21).unwrap() * DAY + 43_200;
        let december = civil_days(2026, 12, 21).unwrap() * DAY + 43_200;
        assert_eq!(daylight(june, 90.).unwrap(), 24.);
        assert_eq!(daylight(december, 90.).unwrap(), 0.);
        assert!((daylight(march + 43_200, 0.).unwrap() - 12.).abs() < 1e-12);
        assert_eq!(
            local_to_utc(march, 43_200, 0).unwrap(),
            local_to_utc(march, 75_600, 540).unwrap()
        );
        assert!(solar_direction(june, 91., 0.).is_err());
        assert!(solar_direction(june, 0., 181.).is_err());
    }

    #[test]
    fn solar_series_limits_and_cancel() {
        let args = [
            Value::Number(2024.),
            Value::Number(43_200.),
            Value::Number(540.),
            Value::Number(35.),
            Value::Number(139.),
        ];
        assert_eq!(call(K::SolarAnalemma, &args).unwrap().len(), 366);
        let refs: Vec<_> = args.iter().collect();
        assert!(run(K::SolarAnalemma, &refs, &|| true).is_err());
        assert!(number(K::SolarDailyPath, &[0., 0., 0., 0., 721.]).is_err());
    }

    #[test]
    fn camera_projection_and_shadow() {
        let eye = Value::Point([0., 0., 0.]);
        let target = Value::Point([0., 0., -1.]);
        let up = Value::Point([0., 1., 0.]);
        let p = Value::Point([1., 2., -2.]);
        let result = call(
            K::CameraParallelPoint,
            &[p.clone(), eye.clone(), target.clone(), up.clone()],
        );
        assert_eq!(result.unwrap(), vec![Value::Point([1., 2., 0.])]);
        let result = call(
            K::CameraPerspectivePoint,
            &[
                p,
                eye.clone(),
                target,
                up,
                Value::Number(90.),
                Value::Number(1.),
            ],
        )
        .unwrap();
        let Value::Point(q) = &result[0] else {
            panic!("point required")
        };
        assert!((q[0] - 0.5).abs() < 1e-12 && (q[1] - 1.).abs() < 1e-12);
        assert!(call(K::CameraDirection, &[eye.clone(), eye]).is_err());
        assert_eq!(
            call(
                K::SolarShadowPoint,
                &[
                    Value::Point([2., 3., 4.]),
                    Value::Point([1., 0., 1.]),
                    Value::Number(0.)
                ]
            )
            .unwrap(),
            vec![Value::Point([-2., 3., 0.])]
        );
        assert!(
            call(
                K::SolarShadowPoint,
                &[
                    Value::Point([0., 0., 1.]),
                    Value::Point([1., 0., 0.]),
                    Value::Number(0.)
                ]
            )
            .is_err()
        );
    }

    #[test]
    fn all_new_nodes_are_registered_and_api_visible() {
        let kinds: Vec<_> = K::all().iter().copied().filter(|&k| is_kind(k)).collect();
        assert_eq!(kinds.len(), 27);
        for kind in kinds {
            assert_eq!(kind.spec().label, spec(kind).unwrap().label);
            assert!(crate::graph_api::permitted(kind));
        }
    }
}
