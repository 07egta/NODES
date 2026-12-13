"""Independent Chromium oracle for SVG absolute lengths; no NODES dependency.

Optional --nodes-svg PATH runs the candidate CLI on each trusted fixture and
checks its exported SVG in the same browser. This never tests the native CAD
bridge directly. Requires playwright and a local Chromium installation.
"""
import argparse
import math
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
from xml.etree import ElementTree as ET

from playwright.sync_api import sync_playwright

NS = "http://www.w3.org/2000/svg"
# All pairs are 96 x 48 CSS px (25.4 x 12.7 mm), by CSS absolute-unit definition.
UNITS = [
    ("number", "96", "48"), ("px", "96px", "48px"),
    ("in", "1in", "0.5in"), ("mm", "25.4mm", "12.7mm"),
    ("cm", "2.54cm", "1.27cm"), ("pt", "72pt", "36pt"),
    ("pc", "6pc", "3pc"), ("Q", "101.6Q", "50.8Q"),
]
MM_PER_PX = 25.4 / 96
EPS_MM = 0.01  # Browser length/layout approximation, not CAD precision.


def fixture(width, height, mapped):
    view = ' viewBox="6 4 48 24"' if mapped else ''
    return (f'<svg xmlns="{NS}" width="{width}" height="{height}"{view}>'
            '<line id="mixed" x1="9pt" y1="0.125in" x2="12.7mm" y2="0.5pc" stroke="black"/>'
            '<path id="closed" d="M12 12 L24 8 Q36 24 48 8 Z" fill="none" stroke="black"/>'
            '</svg>')


def expected(mapped):
    # User units are CSS px without viewBox; otherwise scale=2 with origin (6,4).
    # Explicit conversion to a CAD-style bottom-left origin is in the oracle,
    # not an assertion that the NODES native curve bridge has run.
    def point(x, y):
        if mapped:
            x, y = 2 * (x - 6), 2 * (y - 4)
        return [x * MM_PER_PX, (48 - y) * MM_PER_PX]
    return {"page": [25.4, 12.7], "line_start": point(12, 12),
            "line_end": point(48, 8), "path_start": point(12, 12),
            "path_join": point(24, 8), "path_mid": point(36, 16),
            "path_end": point(12, 12), "bbox_lo": point(12, 16),
            "bbox_hi": point(48, 8)}


MEASURE = r'''source => {
    const xml = new DOMParser().parseFromString(source, 'image/svg+xml');
    if (xml.querySelector('parsererror')) throw Error('invalid XML');
    const root = document.importNode(xml.documentElement, true);
    document.body.replaceChildren(root);
    const page = root.getBoundingClientRect();
    const line = root.querySelector('#mixed'), path = root.querySelector('#closed');
    if (!line || !path) throw Error('missing geometry ID');
    const mm = 25.4 / 96;
    const cad = (el, p) => {
        const v = new DOMPoint(p.x, p.y).matrixTransform(el.getScreenCTM());
        return [(v.x-page.left)*mm, (page.bottom-v.y)*mm];
    };
    const at = (el, length) => cad(el, el.getPointAtLength(length));
    const first = Math.hypot(12, -4), last = Math.hypot(36, -4);
    const total = path.getTotalLength(), box = path.getBBox();
    return {page:[page.width*mm,page.height*mm], line_start:at(line,0),
      line_end:at(line,line.getTotalLength()), path_start:at(path,0),
      path_join:at(path,first), path_mid:at(path,first+(total-first-last)/2),
      path_end:at(path,total), bbox_lo:cad(path,{x:box.x,y:box.y+box.height}),
      bbox_hi:cad(path,{x:box.x+box.width,y:box.y})};
}'''


def verify(page, source, mapped, label):
    root = ET.fromstring(source)
    if root.tag != f"{{{NS}}}svg":
        raise AssertionError(f"{label}: incorrect root namespace")
    actual = page.evaluate(MEASURE, source)
    errors = []
    for key, target in expected(mapped).items():
        error = math.dist(actual[key], target)
        if not math.isfinite(error) or error > EPS_MM:
            raise AssertionError(f"{label} {key}: {actual[key]} != {target}; error={error} mm")
        errors.append(error)
    return max(errors)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--nodes-svg', type=Path, help='optional compiled candidate CLI')
    args = parser.parse_args()
    cli = args.nodes_svg.resolve() if args.nodes_svg else None
    executable = os.getenv('CHROMIUM_EXECUTABLE') or shutil.which('chromium') or shutil.which('chromium-browser')
    maxima = {'source': 0., 'roundtrip': 0.}
    with sync_playwright() as pw, tempfile.TemporaryDirectory() as tmp:
        browser = pw.chromium.launch(executable_path=executable, headless=True)
        print('Chromium', browser.version)
        page = browser.new_page(viewport={'width': 800, 'height': 600})
        page.route('**/*', lambda route: route.abort())
        page.set_content('<!doctype html><meta http-equiv="Content-Security-Policy" content="default-src \'none\'"><body></body>')
        for name, width, height in UNITS:
            for mapped in (False, True):
                label = f'{name}/{"viewBox" if mapped else "no-viewBox"}'
                source = fixture(width, height, mapped)
                maxima['source'] = max(maxima['source'], verify(page, source, mapped, label))
                if cli:
                    src, dst = Path(tmp)/'in.svg', Path(tmp)/'out.svg'
                    src.write_text(source, encoding='utf-8')
                    dst.unlink(missing_ok=True)
                    subprocess.run([str(cli), '--roundtrip', str(src), str(dst)], check=True, timeout=30)
                    maxima['roundtrip'] = max(maxima['roundtrip'], verify(page, dst.read_text(encoding='utf-8'), mapped, label + '/roundtrip'))
        browser.close()
    count = 2 * len(UNITS)
    print(f'PASS browser source: {count} fixtures x 9 measurements; max error={maxima["source"]:.9g} mm')
    if cli:
        print(f'PASS CLI roundtrip: {count} fixtures x 9 measurements; max error={maxima["roundtrip"]:.9g} mm')
    else:
        print('NOT RUN: NODES CLI roundtrip and native CAD geometry')


if __name__ == '__main__':
    main()
