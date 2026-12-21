"""Independent SVG unit reference; optional verification of actual CLI output."""
import argparse
import csv
import math
import os
from pathlib import Path
import subprocess
import tempfile
from xml.etree import ElementTree as ET

from playwright.sync_api import sync_playwright

NS = 'http://www.w3.org/2000/svg'
MM = 25.4 / 96
EPS = 0.005  # mm: browser layout quantization, not CAD tolerance
ROOT = Path(__file__).resolve().parent


def source(root, rows, scale):
    box = ' viewBox="0 0 96 48"' if scale == 2 else ''
    lines = ''.join(f'<line id="u-{r["unit"]}" x1="12" y1="6" '
                    f'x2="{r["x2"]}" y2="{r["y2"]}"/>' for r in rows)
    return (f'<svg xmlns="{NS}" width="{root["width"]}" height="{root["height"]}"{box}>'
            '<path id="baseline" d="M12 6 L48 24"/>' + lines + '</svg>')


def check(page, svg, rows, scale):
    xml = ET.fromstring(svg)
    assert xml.tag == f'{{{NS}}}svg'
    expected_ids = ['baseline'] + ['u-' + r['unit'] for r in rows]
    assert sorted(e.get('id') for e in xml.iter() if e.get('id')) == sorted(expected_ids)
    page.set_content('<html><body style="margin:0">' + svg + '</body></html>')
    result = page.evaluate('''ids => {
      const svg = document.querySelector('svg'), b = svg.getBoundingClientRect();
      return { size: [b.width, b.height], paths: ids.map(id => {
        const e = document.getElementById(id), m = e.getScreenCTM();
        const len = e.getTotalLength();
        return [0, len].map(t => {
          const p = e.getPointAtLength(t).matrixTransform(m);
          return [p.x-b.left, p.y-b.top];
        });
      }) };
    }''', expected_ids)
    size = [v * MM for v in result['size']]
    size_error = max(abs(a-b) for a,b in zip(size, [50.8, 25.4]))
    expected = [(12*scale*MM, 25.4-6*scale*MM),
                (48*scale*MM, 25.4-24*scale*MM)]
    error = 0.0
    for id_, pts in zip(expected_ids, result['paths']):
        actual = [(x*MM, 25.4-y*MM) for x,y in pts]
        delta = max(math.dist(a,b) for a,b in zip(actual, expected))
        assert delta <= EPS, (id_, scale, actual, expected, delta)
        error = max(error, delta)
    assert size_error <= EPS, (size, size_error)
    return size_error, error


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--codec', type=Path, help='built nodes-svg executable; checks its actual exported SVG')
    args = parser.parse_args()
    codec = args.codec.resolve(strict=True) if args.codec else None
    with (ROOT / 'cases.csv').open(encoding='utf-8', newline='') as f:
        rows = list(csv.DictReader(f))
    assert len(rows) == 8 and len({r['unit'] for r in rows}) == 8
    worst_size = worst_point = 0.0
    checked = 0
    with sync_playwright() as p, tempfile.TemporaryDirectory() as tmp:
        browser = p.chromium.launch(executable_path=os.environ.get('CHROMIUM_EXECUTABLE'), args=['--no-sandbox'])
        print('Chromium', browser.version)
        page = browser.new_page()
        for root in rows:
            for scale in (1, 2):
                svg = source(root, rows, scale)
                variants = [svg]
                if codec:
                    inp = Path(tmp) / f'{root["unit"]}-{scale}-in.svg'
                    out = Path(tmp) / f'{root["unit"]}-{scale}-out.svg'
                    inp.write_text(svg, encoding='utf-8')
                    subprocess.run([str(codec), '--roundtrip', str(inp), str(out)], check=True, timeout=30)
                    variants.append(out.read_text(encoding='utf-8'))
                for variant in variants:
                    size_error, point_error = check(page, variant, rows, scale)
                    worst_size = max(worst_size, size_error)
                    worst_point = max(worst_point, point_error)
                    checked += 1
        browser.close()
    print(f'{checked} documents, {checked * 9} paths, max size error {worst_size:.9g} mm, '
          f'max endpoint error {worst_point:.9g} mm; '
          + ('includes actual codec output' if codec else 'reference inputs ONLY, no codec execution'))


if __name__ == '__main__':
    main()
