// A hung WebView or an early exit without the success receipt must fail the check.
import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
const bin = resolve('apps/desktop/src-tauri/target/debug/open-source-skydive' +
   (process.platform === 'win32' ? '.exe' : ''));
const child = spawnSync(bin, ['--smoke-test'], { encoding:'utf8', timeout: 45000 });
if (child.status !== 0 || !child.stdout?.includes('practice smoke passed=true')) {
  console.error('Desktop smoke failed',child.status,child.error?.code || '',child.stdout || '',child.stderr?.slice(-1200) || '');
  process.exit(1);
}
console.log('Verified dry-run launch routing, guide, cancel, correction, format and undo.');
