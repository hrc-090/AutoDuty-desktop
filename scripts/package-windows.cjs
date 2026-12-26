// Keep the existing Windows release layout so the 1.x updater can install 2.x.
const { execFileSync } = require('node:child_process');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const root = path.resolve(__dirname, '..');
const version = require('../resources/app/package.json').version;
const run = (program, args) => execFileSync(program, args, { cwd: root, stdio: 'inherit' });
const npm = (...args) => run(process.execPath, [process.env.npm_execpath, ...args]);

assert.equal(process.platform, 'win32', 'Use a Windows x64 host with Rust MSVC');
assert.equal(process.arch, 'x64');
assert.equal(require('../frontend/package.json').version, version);
const manifest = ['--manifest-path', 'src-tauri/Cargo.toml', '--locked'];
const metadata = JSON.parse(execFileSync('cargo',
  ['metadata', ...manifest, '--no-deps', '--format-version', '1'], { cwd: root }));
for (const pkg of metadata.packages) assert.equal(pkg.version, version, pkg.name);
const rustc = execFileSync('rustc', ['-vV'], { encoding: 'utf8' });
assert.match(rustc, /host: x86_64-pc-windows-msvc/);
console.log(rustc);
const release = path.join(root, 'release');
const portable = path.join(release, 'win-unpacked');
const installer = path.join(release, 'AutoDuty-Setup-' + version + '.exe');
const binary = path.join(portable, 'AutoDuty.exe');
const output = path.join(metadata.target_directory, 'release');
const bundle = path.join(output, 'bundle', 'nsis', 'AutoDuty_' + version + '_x64-setup.exe');

fs.mkdirSync(portable, { recursive: true });
assert(fs.readdirSync(portable).every(name => name.toLowerCase() === 'autoduty.exe'),
  'Use an empty release/win-unpacked directory to avoid shipping obsolete files.');
npm('run', 'build:rust', '--prefix', 'frontend');
const flags = [...manifest, '--features', 'custom-protocol', '--release'];
run('cargo', ['test', '--workspace', ...flags]);
run('cargo', ['build', ...flags]);
// MSVC links WebView2Loader statically. Bundle type information belongs to the installer only.
fs.copyFileSync(path.join(output, 'autoduty.exe'), binary);
npm('run', 'tauri', '--prefix', 'frontend', '--', 'bundle', '--ci');
fs.copyFileSync(bundle, installer);
console.log('Created', installer, 'and', binary);
if (process.env.GITHUB_ACTIONS === 'true' && process.env.RUNNER_ENVIRONMENT === 'github-hosted') {
  run(process.execPath, ['frontend/test/windows.cjs', installer, binary]);
}
