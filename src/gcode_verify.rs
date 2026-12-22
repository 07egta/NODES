//! Independent, offline read-back of the restricted NODES automatic G-code dialect.
//! Not a general firmware interpreter or a certificate of machine safety.

use crate::gcode_job::{
    Firmware, GcodeJob, MAX_OUTPUT_BYTES, Op, PathKind, ScriptMode, Stats, bridge_fan_switch,
    dist3, extrusion_e, leveling_command, purge_span,
};
use std::io::Write;
use std::path::Path;

/// Measurements from the serialized body, excluding startup purge and shutdown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OutputAudit {
    pub print_moves: usize,
    pub travel_moves: usize,
    pub layer_markers: usize,
    pub filament_mm: f64,
    pub print_mm: f64,
}

fn fail(message: &str) -> String {
    format!("G-code 読み戻し検証: {message}")
}

fn automatic(job: &GcodeJob) -> Result<(), String> {
    if job.start.mode != ScriptMode::Auto || job.end.mode != ScriptMode::Auto {
        return Err(fail(
            "ユーザー開始・終了コードは検証対象外です。自動モードを選択してください。",
        ));
    }
    Ok(())
}

fn code_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter_map(|line| {
        let code = line.split(';').next()?.trim();
        (!code.is_empty()).then_some(code)
    })
}

fn expect<'a>(lines: &mut impl Iterator<Item = &'a str>, wanted: &str) -> Result<(), String> {
    let actual = lines.next().ok_or_else(|| fail("命令が不足しています。"))?;
    if actual != wanted {
        return Err(fail(&format!("想定した命令 {wanted} と一致しません。")));
    }
    Ok(())
}

fn within(actual: f64, expected: f64, tolerance: f64) -> Result<(), String> {
    if !actual.is_finite() || !expected.is_finite() || (actual - expected).abs() > tolerance + 1e-8
    {
        return Err(fail("移動・押出・速度の数値が元の経路と一致しません。"));
    }
    Ok(())
}

fn bounded(pos: [f64; 3], bed: [f64; 3]) -> Result<(), String> {
    if pos
        .iter()
        .zip(bed)
        .any(|(&v, limit)| !(0.0..=limit).contains(&v))
    {
        return Err(fail("書式化後の座標が造形範囲外です。"));
    }
    Ok(())
}

fn rounded(value: f64, digits: usize) -> Result<f64, String> {
    format!("{value:.digits$}")
        .parse()
        .map_err(|_| fail("数値の書式が不正です。"))
}

fn verify_header(job: &GcodeJob, header: &str) -> Result<(), String> {
    let pr = &job.printer;
    let pf = &job.profile;
    let mut lines = code_lines(header);
    expect(&mut lines, "G21")?;
    expect(&mut lines, "G90")?;
    // Same order as the writer in gcode_job: heat (wait for both), home, level.
    let macros = pr.use_klipper_macros && pr.spec.firmware == Firmware::Klipper;
    if macros {
        expect(&mut lines, "PRINT_START")?;
    } else {
        if pr.heated {
            expect(&mut lines, &format!("M140 S{:.0}", pf.bed_c))?;
            expect(&mut lines, &format!("M104 S{:.0}", pf.nozzle_c))?;
            expect(&mut lines, "M107")?;
            expect(&mut lines, &format!("M190 S{:.0}", pf.bed_c))?;
            expect(&mut lines, &format!("M109 S{:.0}", pf.nozzle_c))?;
        }
        expect(&mut lines, "G28")?;
        if let Some(cmd) = leveling_command(pr.spec) {
            expect(&mut lines, cmd)?;
        }
    }
    expect(&mut lines, "G21")?;
    expect(&mut lines, "G90")?;
    expect(&mut lines, if pf.relative_e { "M83" } else { "M82" })?;
    expect(&mut lines, "G92 E0")?;
    if pr.heated && !macros {
        let (x0, x1, purge_y) = purge_span(pr);
        let z = rounded(pf.layer_h, 3)?;
        bounded([rounded(x0, 3)?, rounded(purge_y, 3)?, z], pr.bed)?;
        bounded([rounded(x1, 3)?, rounded(purge_y, 3)?, z], pr.bed)?;
        let e = extrusion_e(x1 - x0, pf.width, pf.layer_h, pr.filament_d);
        if x1 <= x0 || rounded(e, 5)? <= 0.0 {
            return Err(fail("捨て打ち線の長さまたは押出量がゼロです。"));
        }
        expect(
            &mut lines,
            &format!(
                "G0 X{x0:.3} Y{purge_y:.3} Z{:.3} F{:.0}",
                pf.layer_h,
                pf.speed_travel * 60.0
            ),
        )?;
        expect(
            &mut lines,
            &format!(
                "G1 X{x1:.3} Y{purge_y:.3} E{e:.5} F{:.0}",
                pf.speed_first * 60.0
            ),
        )?;
        expect(&mut lines, "G92 E0")?;
    }
    if lines.next().is_some() {
        return Err(fail("開始コードに未知の命令があります。"));
    }
    Ok(())
}

/// Parse only the five numeric words emitted by the NODES motion writer.
/// A duplicate word, unsupported axis, unknown command, or non-finite number is an error.
fn motion(line: &str, command: &str) -> Result<[Option<f64>; 5], String> {
    let mut words = line.split_ascii_whitespace();
    if words.next() != Some(command) {
        return Err(fail("経路の命令種別・順序が一致しません。"));
    }
    let mut values = [None; 5];
    for word in words {
        let index = match word.as_bytes().first() {
            Some(b'X') => 0,
            Some(b'Y') => 1,
            Some(b'Z') => 2,
            Some(b'E') => 3,
            Some(b'F') => 4,
            _ => return Err(fail("移動命令に未知の引数があります。")),
        };
        let number = word.get(1..).ok_or_else(|| fail("数値がありません。"))?;
        if number.is_empty()
            || !number
                .bytes()
                .all(|b| b.is_ascii_digit() || b == b'.' || b == b'-')
        {
            return Err(fail("移動命令の数値書式が不正です。"));
        }
        let value: f64 = number.parse().map_err(|_| fail("数値を読めません。"))?;
        if !value.is_finite() || values[index].replace(value).is_some() {
            return Err(fail("非有限値または重複した引数です。"));
        }
    }
    Ok(values)
}

fn required(value: Option<f64>) -> Result<f64, String> {
    value.ok_or_else(|| fail("移動命令に必要な引数がありません。"))
}

fn verify_footer(
    job: &GcodeJob,
    footer: &str,
    e: f64,
    top: f64,
    last_z: f64,
) -> Result<(), String> {
    let pr = &job.printer;
    let pf = &job.profile;
    let mut lines = code_lines(footer);
    if pf.retract_mm > 0.0 {
        let end_e = if pf.relative_e {
            -pf.retract_mm
        } else {
            e - pf.retract_mm
        };
        expect(
            &mut lines,
            &format!("G1 E{end_e:.5} F{:.0}", pf.retract_speed * 60.0),
        )?;
    }
    let lift = (top + 10.0).min(pr.bed[2]).max(last_z);
    bounded([0.0, rounded(pr.bed[1], 3)?, rounded(lift, 3)?], pr.bed)?;
    expect(
        &mut lines,
        &format!("G0 Z{lift:.3} F{:.0}", pf.speed_travel * 60.0),
    )?;
    expect(
        &mut lines,
        &format!("G0 X0.000 Y{:.3} F{:.0}", pr.bed[1], pf.speed_travel * 60.0),
    )?;
    if pr.heated {
        expect(&mut lines, "M104 S0")?;
        expect(&mut lines, "M140 S0")?;
        expect(&mut lines, "M107")?;
    }
    expect(&mut lines, "M84")?;
    if lines.next().is_some() {
        return Err(fail("終了コードに未知の命令があります。"));
    }
    Ok(())
}

/// Read back an automatically generated file and compare every executable command
/// with the existing job's move stream. No file or device access occurs here.
/// Custom scripts and arbitrary G-code dialects are deliberately unsupported.
pub fn verify_generated(
    job: &GcodeJob,
    text: &str,
    cancel: &dyn Fn() -> bool,
) -> Result<OutputAudit, String> {
    automatic(job)?;
    if text.len() > MAX_OUTPUT_BYTES || text.chars().any(|c| c.is_control() && c != '\n') {
        return Err(fail("ファイルサイズまたは制御文字が不正です。"));
    }
    let issues = job.check(cancel)?;
    if let Some(issue) = issues.iter().find(|issue| issue.error) {
        return Err(fail(&issue.text));
    }
    verify_checked(job, text, cancel)
}

fn verify_checked(
    job: &GcodeJob,
    text: &str,
    cancel: &dyn Fn() -> bool,
) -> Result<OutputAudit, String> {
    if cancel() {
        return Err(fail("中断しました。"));
    }
    if text.lines().filter(|l| *l == ";BODY-START").count() != 1
        || text.lines().filter(|l| *l == ";BODY-END").count() != 1
    {
        return Err(fail("本体の境界が不足または重複しています。"));
    }
    let (header, rest) = text
        .split_once("\n;BODY-START\n")
        .ok_or_else(|| fail("本体の開始がありません。"))?;
    let (body, footer) = rest
        .split_once("\n;BODY-END\n")
        .ok_or_else(|| fail("本体の終了がありません。"))?;
    verify_header(job, header)?;
    let mut lines = code_lines(body);
    let mut markers = body
        .lines()
        .filter(|line| line.starts_with(";LAYER:") || line.starts_with(";Z:"));
    let pr = &job.printer;
    let pf = &job.profile;
    let off = pr.offset();
    let mut report = OutputAudit::default();
    let mut e_abs = 0.0;
    let mut actual_e = 0.0;
    let mut expected_filament = 0.0;
    let mut expected_length = 0.0;
    let mut last_position = None;
    let mut last_z = 0.0;
    let mut top_z = 0.0_f64;
    let mut feed = None;
    let mut fan = false;
    let mut next_change = 0;
    let mut last_layer = None;
    let normal_fan = (pf.fan_pct * 2.55).round();
    let bridge_fan = pf.bridge_fan_pct.map(|p| (p * 2.55).round());
    let mut bridge_active = false;
    job.walk(cancel, &mut |m| {
        if m.op != Op::Layer {
            let want = fan && m.op == Op::Print && m.bridge;
            if let Some(v) = bridge_fan_switch(&mut bridge_active, want, normal_fan, bridge_fan) {
                expect(&mut lines, &format!("M106 S{v:.0}"))?;
            }
        }
        match m.op {
            Op::Layer => {
                if last_layer.is_some_and(|previous| previous > m.layer) {
                    return Err(fail("経路の層番号が逆戻りしています。"));
                }
                last_layer = Some(m.layer);
                let mut change = false;
                while job
                    .color_changes
                    .get(next_change)
                    .is_some_and(|&l| l <= m.layer)
                {
                    next_change += 1;
                    change = true;
                }
                if change && pr.can_emit_m600() {
                    expect(&mut lines, "M600")?;
                }
                expect(&mut markers, &format!(";LAYER:{}", m.layer))?;
                expect(&mut markers, &format!(";Z:{:.3}", m.to[2]))?;
                report.layer_markers += 1;
                if pr.heated
                    && pf.fan_pct > 0.0
                    && !fan
                    && (m.layer >= pf.fan_from_layer || m.kind == PathKind::Spiral)
                {
                    expect(
                        &mut lines,
                        &format!("M106 S{:.0}", (pf.fan_pct * 2.55).round()),
                    )?;
                    fan = true;
                }
                return Ok(());
            }
            Op::Dwell(ms) => return expect(&mut lines, &format!("G4 P{ms}")),
            _ => {}
        }
        let line = lines
            .next()
            .ok_or_else(|| fail("移動命令が不足しています。"))?;
        let travel = m.op == Op::Travel;
        let [x, y, z, e, f] = motion(line, if travel { "G0" } else { "G1" })?;
        if let Some(f) = f {
            feed = Some(f);
        }
        within(required(feed)?, (m.feed * 60.0).round(), 0.0)?;
        if required(feed)? <= 0.0 {
            return Err(fail("速度が正ではありません。"));
        }
        let moving = travel || m.op == Op::Print;
        let next = if moving {
            let pos = [required(x)?, required(y)?, required(z)?];
            bounded(pos, pr.bed)?;
            within(pos[0], m.to[0] + off[0], 0.0005)?;
            within(pos[1], m.to[1] + off[1], 0.0005)?;
            within(pos[2], m.to[2], 0.00005)?;
            last_z = m.to[2];
            Some(pos)
        } else {
            if x.is_some() || y.is_some() || z.is_some() {
                return Err(fail("押出専用命令に座標があります。"));
            }
            None
        };
        if travel {
            if e.is_some() {
                return Err(fail("移動命令に押出量があります。"));
            }
            report.travel_moves += 1;
        } else {
            e_abs += m.e;
            let actual = required(e)?;
            within(actual, if pf.relative_e { m.e } else { e_abs }, 0.000005)?;
            let delta = if pf.relative_e {
                actual
            } else {
                actual - actual_e
            };
            actual_e = if pf.relative_e {
                actual_e + actual
            } else {
                actual
            };
            if m.op == Op::Print {
                let from = last_position.ok_or_else(|| fail("押出の開始座標がありません。"))?;
                let to = next.ok_or_else(|| fail("押出の終了座標がありません。"))?;
                let length = dist3(from, to);
                if delta <= 0.0 || length <= 0.0 {
                    return Err(fail("丸め後に押出量または経路長がゼロになりました。"));
                }
                report.print_moves += 1;
                report.filament_mm += delta;
                report.print_mm += length;
                expected_filament += m.e;
                expected_length += dist3(m.from, m.to);
                top_z = top_z.max(m.to[2]);
            } else if (m.op == Op::Retract && delta >= 0.0)
                || (m.op == Op::Unretract && delta <= 0.0)
            {
                return Err(fail("引き戻し・復帰の方向が不正です。"));
            }
        }
        if let Some(pos) = next {
            last_position = Some(pos);
        }
        Ok(())
    })?;
    if let Some(v) = bridge_fan_switch(&mut bridge_active, false, normal_fan, bridge_fan) {
        expect(&mut lines, &format!("M106 S{v:.0}"))?;
    }
    if lines.next().is_some() || markers.next().is_some() {
        return Err(fail("本体に余分な命令または層マーカーがあります。"));
    }
    if report.print_moves == 0 {
        return Err(fail("押出経路がありません。"));
    }
    within(
        report.filament_mm,
        expected_filament,
        expected_filament * 0.02,
    )?;
    within(report.print_mm, expected_length, expected_length * 0.02)?;
    verify_footer(job, footer, e_abs, top_z, last_z)?;
    if cancel() {
        return Err(fail("中断しました。"));
    }
    Ok(report)
}

/// Render and verify automatic G-code in memory before returning it.
pub fn render_verified(
    job: &GcodeJob,
    cancel: &dyn Fn() -> bool,
) -> Result<(String, Stats, OutputAudit), String> {
    automatic(job)?;
    let (text, stats) = job.render(cancel)?;
    let audit = verify_checked(job, &text, cancel)?;
    Ok((text, stats, audit))
}

/// Explicit file-only export. A failed audit never opens the destination.
pub fn write_verified(
    path: &Path,
    job: &GcodeJob,
    cancel: &dyn Fn() -> bool,
) -> Result<(Stats, OutputAudit), String> {
    let (text, stats, audit) = render_verified(job, cancel)?;
    if cancel() {
        return Err(fail("中断しました。"));
    }
    crate::persistence::atomic_write(path, |file| file.write_all(text.as_bytes()))?;
    Ok((stats, audit))
}

/// Independently read the direct vase writer's restricted automatic dialect.
/// The direct writer uses XY length (not 3D length) for extrusion, including
/// the purge. This verifies the existing contract, not the slicer's geometry.
pub fn verify_vase(
    settings: &crate::gcode::GcodeSettings,
    text: &str,
    report: &crate::gcode::GcodeReport,
) -> Result<(), String> {
    settings.validate()?;
    if text.len() > MAX_OUTPUT_BYTES
        || text.chars().any(|c| c.is_control() && c != '\n')
        || text.lines().filter(|l| *l == ";BODY-START").count() != 1
        || text.lines().filter(|l| *l == ";BODY-END").count() != 1
    {
        return Err(fail("花瓶モードの出力境界が不正です。"));
    }
    let (header, rest) = text
        .split_once("\n;BODY-START\n")
        .ok_or_else(|| fail("本体の開始がありません。"))?;
    let (body, footer) = rest
        .split_once("\n;BODY-END\n")
        .ok_or_else(|| fail("本体の終了がありません。"))?;
    let mut head = code_lines(header);
    expect(&mut head, &format!("M140 S{:.0}", settings.bed_c))?;
    expect(&mut head, &format!("M104 S{:.0}", settings.nozzle_c))?;
    for cmd in ["G21", "G90", "M82", "M107", "G28"] {
        expect(&mut head, cmd)?;
    }
    expect(&mut head, &format!("M190 S{:.0}", settings.bed_c))?;
    expect(&mut head, &format!("M109 S{:.0}", settings.nozzle_c))?;
    expect(&mut head, "G92 E0")?;

    let mut last_pos: Option<[f64; 3]> = None;
    let mut last_e = 0.0;
    let mut feed = None;
    let mut body_prints = 0;
    let mut fan_seen = false;
    let e_per_mm = settings.line_width_mm * settings.layer_height_mm
        / (std::f64::consts::PI * (settings.filament_mm / 2.0).powi(2));
    let mut purge_moves = 0;
    for (is_body, line) in head
        .map(|line| (false, line))
        .chain(code_lines(body).map(|line| (true, line)))
    {
        if is_body && line.starts_with("M106 ") {
            if fan_seen || line != format!("M106 S{:.0}", (settings.fan_percent * 2.55).round()) {
                return Err(fail("ファン命令が不正です。"));
            }
            fan_seen = true;
            continue;
        }
        let travel = line.starts_with("G0 ");
        if !is_body {
            purge_moves += 1;
            if purge_moves > 2 || travel != (purge_moves == 1) {
                return Err(fail("捨て打ち線の命令順が不正です。"));
            }
        }
        let [x, y, z, e, f] = motion(line, if travel { "G0" } else { "G1" })?;
        let pos = [required(x)?, required(y)?, required(z)?];
        bounded(pos, settings.bed_mm)?;
        if !is_body {
            let purge_x = if purge_moves == 1 {
                10.0
            } else {
                130.0_f64.min(settings.bed_mm[0] - 10.0)
            };
            within(pos[0], purge_x, 0.0005)?;
            within(pos[1], 4.0, 0.0)?;
            within(pos[2], settings.layer_height_mm, 0.00005)?;
        }
        if let Some(f) = f {
            feed = Some(f);
        }
        let expected_feed = if travel {
            settings.travel_mm_s
        } else {
            settings.speed_mm_s
        };
        within(required(feed)?, (expected_feed * 60.0).round(), 0.0)?;
        if required(feed)? <= 0.0 {
            return Err(fail("速度が正ではありません。"));
        }
        if travel {
            if e.is_some() {
                return Err(fail("移動命令に押出量があります。"));
            }
        } else {
            let previous = last_pos.ok_or_else(|| fail("押出の開始座標がありません。"))?;
            let length = (pos[0] - previous[0]).hypot(pos[1] - previous[1]);
            let current_e = required(e)?;
            let delta = current_e - last_e;
            if delta < 0.0 {
                return Err(fail("花瓶モードの押出量が逆行しています。"));
            }
            // The first spiral loop ramps its bead from zero (see `bead_fraction`).
            let flat_top = report.flat_layers as f64 * settings.layer_height_mm;
            let fraction = crate::gcode::bead_fraction(
                (pos[2] + previous[2]) / 2.0,
                flat_top,
                settings.layer_height_mm,
            );
            // Two endpoints rounded to 0.001 mm and two E values to 0.00001 mm. Inside
            // the ramp the fraction also depends on two Z values rounded to 0.0001 mm.
            let ramp_tolerance = if fraction < 1.0 {
                length * e_per_mm * 0.0001 / settings.layer_height_mm
            } else {
                0.0
            };
            within(
                delta,
                length * e_per_mm * fraction,
                0.0015 * e_per_mm + ramp_tolerance + 0.000011,
            )?;
            if !is_body && (length <= 0.0 || delta <= 0.0) {
                return Err(fail("捨て打ち線の長さまたは押出量がゼロです。"));
            }
            if is_body && length > 0.0 && delta > 0.0 {
                body_prints += 1;
            }
            last_e = current_e;
        }
        last_pos = Some(pos);
    }
    if purge_moves != 2 || body_prints == 0 {
        return Err(fail("捨て打ち線または本体の押出がありません。"));
    }
    if fan_seen != (report.spiral_layers > 0) {
        return Err(fail("螺旋層のファン命令が不足または余分です。"));
    }
    within(last_e, report.filament_mm, 0.000005)?;

    let mut end = code_lines(footer);
    let retract = report.filament_mm - 0.8;
    expect(&mut end, &format!("G1 E{retract:.5} F2400"))?;
    let lift = (report.layers as f64 * settings.layer_height_mm + 10.0).min(settings.bed_mm[2]);
    bounded(
        [0.0, rounded(settings.bed_mm[1], 3)?, rounded(lift, 3)?],
        settings.bed_mm,
    )?;
    let feed = settings.travel_mm_s * 60.0;
    expect(&mut end, &format!("G0 Z{lift:.3} F{feed:.0}"))?;
    expect(
        &mut end,
        &format!("G0 X0.000 Y{:.3} F{feed:.0}", settings.bed_mm[1]),
    )?;
    for cmd in ["M104 S0", "M140 S0", "M107", "M84"] {
        expect(&mut end, cmd)?;
    }
    if end.next().is_some() {
        return Err(fail("終了コードに余分な命令があります。"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gcode_job::{PathSeg, Preset, Printer};

    fn job(preset: Preset, relative: bool) -> GcodeJob {
        let mut job = GcodeJob::new(Printer::from_preset(preset));
        job.profile.relative_e = relative;
        job.profile.hop_mm = 0.4;
        for (layer, x) in [(0, 10.0), (1, 30.0)] {
            let z = (f64::from(layer) + 1.0) * job.profile.layer_h;
            job.paths.push(PathSeg {
                pts: vec![
                    [x, 10.0, z],
                    [x + 10.0, 10.0, z],
                    [x + 10.0, 20.0, z],
                    [x, 20.0, z],
                ],
                kind: PathKind::Outer,
                layer,
                rank: 0,
                closed: true,
            });
        }
        job
    }

    #[test]
    fn automatic_round_trip_checks_both_e_modes_and_origins() {
        for preset in [
            Preset::BambuA1MiniCorner,
            Preset::BambuA1MiniCenter,
            Preset::GenericMarlin,
        ] {
            for relative in [false, true] {
                let job = job(preset, relative);
                let (text, stats, audit) = render_verified(&job, &|| false).unwrap();
                assert_eq!(audit.print_moves, 8);
                assert_eq!(audit.layer_markers, 2);
                assert!((audit.print_mm - 80.0).abs() < 1e-8);
                assert!((audit.filament_mm - stats.filament_mm).abs() < 0.001);
                assert_eq!(verify_generated(&job, &text, &|| false).unwrap(), audit);
            }
        }
    }

    #[test]
    fn altered_commands_fail_closed() {
        let job = job(Preset::BambuA1MiniCorner, false);
        let (text, _, _) = render_verified(&job, &|| false).unwrap();
        let (_, body) = text.split_once(";BODY-START\n").unwrap();
        let print = body.lines().find(|l| l.starts_with("G1 X")).unwrap();
        let travel = body.lines().find(|l| l.starts_with("G0 X")).unwrap();
        let e = print
            .split_ascii_whitespace()
            .find(|w| w.starts_with('E'))
            .unwrap();
        let f = travel
            .split_ascii_whitespace()
            .find(|w| w.starts_with('F'))
            .unwrap();
        for corrupt in [
            text.replacen("G21", "G20", 1),
            text.replacen("G90", "G91", 1),
            text.replacen("M82", "M83", 1),
            text.replacen(print, &format!("{print} E0"), 1),
            text.replacen(print, &print.replacen(e, "E999", 1), 1),
            text.replacen(travel, &travel.replacen(f, "F-1", 1), 1),
            text.replacen(travel, "G0 XNaN Y0 Z0 F9000", 1),
            text.replacen("M104 S220", "M104 S301", 1),
            text.replacen("M140 S0", "", 1),
            text.replacen(travel, &travel.replacen(f, "F1", 1), 1),
            text.replacen(print, "", 1),
            text.replacen(travel, "G0 X999 Y0 Z0 F9000", 1),
            text.replacen(";LAYER:0", ";LAYER:999", 1),
            text.replacen(";BODY-END", "G92 X0\n;BODY-END", 1),
            text.replacen("M84", "M84\nG0 X999", 1),
        ] {
            assert_ne!(corrupt, text);
            assert!(verify_generated(&job, &corrupt, &|| false).is_err());
        }
    }

    #[test]
    fn custom_scripts_cancel_and_out_of_bed_are_refused() {
        let mut job = job(Preset::GenericMarlin, true);
        assert!(render_verified(&job, &|| true).is_err());
        job.start.mode = ScriptMode::Custom;
        assert!(render_verified(&job, &|| false).is_err());
        job.start.mode = ScriptMode::Auto;
        job.paths[0].pts[0][0] = 999.0;
        assert!(render_verified(&job, &|| false).is_err());
    }

    #[test]
    fn actual_box_graph_slice_area_and_verified_contours() {
        use crate::gcode_nodes::first_job;
        use crate::model::{Graph, NodeKind as K};

        let mut graph = Graph::default();
        let shape = graph.add(K::Box, [0.0, 0.0]).unwrap();
        graph.node_mut(shape).unwrap().params.extend([
            ("width".to_string(), 20.0),
            ("depth".to_string(), 10.0),
            ("height".to_string(), 2.0),
        ]);
        let printer = graph.add(K::GcodePrinter, [0.0, 0.0]).unwrap();
        let slice = graph.add(K::GcodeSlice, [0.0, 0.0]).unwrap();
        graph.connect(shape, slice, "mesh").unwrap();
        graph.connect(printer, slice, "job").unwrap();
        let contour = graph.add(K::GcodeContour, [0.0, 0.0]).unwrap();
        graph.connect(slice, contour, "job").unwrap();
        graph.node_mut(contour).unwrap().params.extend([
            ("walls".to_string(), 1.0),
            ("bottom_layers".to_string(), 0.0),
            ("inset".to_string(), 0.0),
        ]);
        let evaluated = crate::engine::Evaluator::default().evaluate(&graph, &|| false);
        let job = first_job(evaluated.outputs.get(&contour).unwrap().as_ref().unwrap()).unwrap();
        assert_eq!(job.slices.len(), 10);
        for slice in &job.slices {
            assert_eq!(slice.loops.len(), 1);
            let area = crate::gcode::signed_area(&slice.loops[0]).abs();
            assert!((area - 200.0).abs() < 1e-7, "{area}");
        }
        let (_, stats, audit) = render_verified(&job, &|| false).unwrap();
        assert_eq!(audit.layer_markers, 10);
        // The existing equal-spacing contour samples may round corners;
        // assert the independently measured length matches the planned path,
        // not that the generator is an exact perimeter-offset solver.
        assert!((audit.print_mm - stats.print_mm).abs() < stats.print_mm * 0.02);
        assert!((audit.filament_mm - stats.filament_mm).abs() < stats.filament_mm * 0.02);
    }

    #[test]
    fn named_printer_limits_are_enforced() {
        let mut job = job(Preset::BambuA1MiniCorner, false);
        job.profile.bed_c = 80.0;
        assert!(render_verified(&job, &|| false).is_ok());
        job.profile.bed_c = 81.0;
        assert!(render_verified(&job, &|| false).is_err());
        job.profile.bed_c = 60.0;
        job.printer.bed[0] = 181.0;
        assert!(render_verified(&job, &|| false).is_err());
        job.printer.bed[0] = 180.0;
        job.profile.speed_travel = -1.0;
        assert!(render_verified(&job, &|| false).is_err());
    }

    #[test]
    fn vase_readback_detects_mutated_output() {
        use crate::gcode::{GcodeReport, GcodeSettings};

        let settings = GcodeSettings::default();
        let e = extrusion_e(
            120.0,
            settings.line_width_mm,
            settings.layer_height_mm,
            1.75,
        );
        let total = e + e / 12.0;
        let retract = total - 0.8;
        let text = format!(
            "M140 S60\nM104 S220\nG21\nG90\nM82\nM107\nG28\nM190 S60\nM109 S220\nG92 E0\nG0 X10 Y4 Z0.2 F9000\nG1 X130 Y4 Z0.2 E{e:.5} F2400\n;BODY-START\nG0 X20 Y20 Z0.2 F9000\nG1 X30 Y20 Z0.2 E{total:.5} F2400\n;BODY-END\nG1 E{retract:.5} F2400\nG0 Z10.200 F9000\nG0 X0.000 Y180.000 F9000\nM104 S0\nM140 S0\nM107\nM84\n"
        );
        let report = GcodeReport {
            layers: 1,
            filament_mm: total,
            ..GcodeReport::default()
        };
        assert!(verify_vase(&settings, &text, &report).is_ok());
        for bad in [
            text.replace("F9000", "F-1"),
            text.replace("X30", "XNaN"),
            text.replace("X30", "X181"),
            text.replace("M104 S220", "M104 S301"),
            text.replace(&format!("E{total:.5}"), "E99"),
            text.replace("M140 S0\n", ""),
            text.replace("M84\n", ""),
            text.replace(";BODY-END", ";BODY-END\nG0 X999"),
        ] {
            assert!(verify_vase(&settings, &bad, &report).is_err(), "{bad}");
        }
    }

    #[test]
    fn rejected_job_does_not_replace_existing_file() {
        use std::fs;
        use std::time::{SystemTime, UNIX_EPOCH};

        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = format!(
            "{stamp}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let dir =
            std::env::temp_dir().join(format!("nodes-gcode-audit-{}-{stamp}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("existing.gcode");
        fs::write(&path, b"original").unwrap();
        let mut job = job(Preset::GenericMarlin, false);
        job.paths.swap(0, 1);
        let failed = crate::gcode_nodes::write_job(&path, &job);
        assert!(failed.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"original");
        job.paths.swap(0, 1);
        job.end.mode = ScriptMode::Custom;
        job.end.text = "M84".into();
        let failed = crate::gcode_nodes::write_job(&path, &job);
        let contents = fs::read(&path);
        fs::remove_dir_all(dir).unwrap();
        assert!(failed.is_err());
        assert_eq!(contents.unwrap(), b"original");
    }
}
