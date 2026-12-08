"""Independent browser reference for trusted local fixtures; optional Playwright."""
from pathlib import Path
from playwright.sync_api import sync_playwright
import math
import os

root = Path(__file__).parent
with sync_playwright() as p:
    browser = p.chromium.launch(executable_path=os.environ.get('CHROMIUM_EXECUTABLE'), args=['--no-sandbox'])
    print('Chromium', browser.version)
    page = browser.new_page()
    for name, variant, ids, height in [
        ('meet-nested.svg', None, ['page', 'beziers', 'arc-short', 'arc-long', 'arc-correct', 'arc-degenerate'], 80),
        ('nonuniform.svg', None, ['diagonal', 'quadratic'], 50),
        ('nonuniform.svg', 'xMaxYMin meet', ['diagonal', 'quadratic'], 50),
    ]:
        source = (root / name).read_text(encoding='utf-8')
        if variant:
            source = source.replace('preserveAspectRatio="none"', f'preserveAspectRatio="{variant}"')
        page.set_content('<html><body style="margin:0">' + source + '</body></html>')
        for id in ids:
            r = page.evaluate('''id=>{const e=document.getElementById(id),m=e.getCTM(),L=e.getTotalLength();return {points:[0,1].map(k=>{let q=e.getPointAtLength(k*L).matrixTransform(m);return [q.x,q.y]}),local:Array.from({length:1001},(_,i)=>{let q=e.getPointAtLength(L*i/1000);return [q.x,q.y]})}}''', id)
            mm = 25.4 / 96
            pts = [(x * mm, height - y * mm) for x, y in r['points']]
            if name == 'meet-nested.svg':
                expected = {'page': [(30,80),(90,0)], 'beziers': [(39,45),(41,44)], 'arc-short': [(13,53),(25,49)], 'arc-long': [(13,53),(25,49)], 'arc-correct': [(45,43),(45,51)], 'arc-degenerate': [(43,44),(35,47)]}[id]
            elif variant:
                expected = {'diagonal': [(50,50),(100,0)], 'quadratic': [(50,0),(100,0)]}[id]
            else:
                expected = {'diagonal': [(0,50),(100,0)], 'quadratic': [(0,0),(100,0)]}[id]
            err = max(math.dist(a,b) for a,b in zip(pts,expected))
            # Browser layout quantization and path-length approximation are not CAD tolerances.
            assert err < 0.005, (id, pts, expected)
            extra = ''
            if id in ('arc-short','arc-long','arc-correct'):
                normalized = [((y-10)/6,(10-x)/4) if id != 'arc-correct' else ((x-4)/4,y/2) for x,y in r['local']]
                residual = max(abs(x*x+y*y-1) for x,y in normalized)
                sweep = sum(math.atan2(a[0]*b[1]-a[1]*b[0],a[0]*b[0]+a[1]*b[1]) for a,b in zip(normalized,normalized[1:]))
                target = {'arc-short':math.pi/2,'arc-long':-3*math.pi/2,'arc-correct':math.pi}[id]
                assert residual < 0.002 and abs(sweep-target) < 0.002, (id,residual,sweep)
                extra = f' normalized residual={residual:.8g}, sweep error={abs(sweep-target):.8g}'
            print(name, variant or 'default', id, f'endpoint error={err:.8g} mm'+extra)
    browser.close()
