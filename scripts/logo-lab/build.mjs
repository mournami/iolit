// node scripts/logo-lab/build.mjs [--html-only]
import { build } from 'vite';
import fs from 'node:fs';
import path from 'node:path';

const here = import.meta.dirname;
const root = path.resolve(here, '../..');
const work = path.join(root, 'work/logo-lab');
const out = path.join(root, 'outputs/Iolit-Logo-Lab');
fs.mkdirSync(work, { recursive: true });
fs.mkdirSync(path.dirname(out), { recursive: true });
const result = await build({
  configFile: false, logLevel: 'error',
  build: {
    write: false, target: 'es2022',
    lib: { entry: path.join(here, 'preview.ts'), formats: ['iife'], name: 'IolitLogoPreview' },
  },
});
const js = [result].flat()[0].output.find(o => o.type === 'chunk').code;
const svg = fs.readFileSync(path.join(root, 'ui/src/assets/crystal.svg'), 'utf8');
const fonts = ['Regular', 'SemiBold'].map((name, i) => {
  const data = fs.readFileSync(path.join(root, 'ui/src/assets/fonts/FixelText-' + name + '.woff2'), 'base64');
  return '@font-face{font-family:Fixel;font-weight:' + (i ? 600 : 400) +
    ';src:url(data:font/woff2;base64,' + data + ') format("woff2")}';
}).join('\n');
const license = fs.readFileSync(path.join(root, 'licenses/Fixel-OFL.txt'), 'utf8');
const html = fs.readFileSync(path.join(here, 'index.html'), 'utf8')
  .replace('/*FONTS*/', () => '/*\n' + license + '\n*/\n' + fonts)
  .replace('<!--GEM-->', () => svg)
  .replace('/*SCRIPT*/', () => js);
fs.writeFileSync(out + '.html', html);
if (!process.argv.includes('--html-only')) {
  fs.writeFileSync(path.join(work, 'page.h'),
    'static const unsigned char page[] = {' + Buffer.from(html).join(',') + ',0};\n' +
    'static const unsigned char crystal[] = {' + Buffer.from(svg).join(',') + '};\n');
}
