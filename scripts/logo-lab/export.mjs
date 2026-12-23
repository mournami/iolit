// Bundle the production renderer so packaged icons match the default theme.
import { build } from 'vite';
import { writeFileSync } from 'node:fs';
import { resolve } from 'node:path';

const result = await build({
  configFile: false, logLevel: 'error',
  build: {
    write: false, target: 'es2022',
    lib: { entry: resolve('ui/src/brandMark.ts'), formats: ['es'] },
  },
});
const js = [result].flat()[0].output.find(o => o.type === 'chunk').code;
const { markSvg } = await import('data:text/javascript;base64,' + Buffer.from(js).toString('base64'));
const svg = markSvg();
for (const name of ['icon', 'icon-dark']) writeFileSync('resources/' + name + '.svg', svg);
