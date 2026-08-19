#!/usr/bin/env node

/**
 * Link.ai CLI Wrapper for Node.js / NPM (`npx linkc`)
 */

const { spawn } = require('child_process');
const path = require('path');
const fs = require('fs');

const platform = process.platform;
const arch = process.arch;

function findBinary() {
  const ext = platform === 'win32' ? '.exe' : '';
  const localBuild = path.join(__dirname, '..', 'compiler', 'target', 'release', `linkc${ext}`);
  const localDebug = path.join(__dirname, '..', 'compiler', 'target', 'debug', `linkc${ext}`);

  if (fs.existsSync(localBuild)) return localBuild;
  if (fs.existsSync(localDebug)) return localDebug;

  // Platform specific prebuilt binary directory
  const prebuilt = path.join(__dirname, '..', 'dist', `linkc-${platform}-${arch}${ext}`);
  if (fs.existsSync(prebuilt)) return prebuilt;

  return null;
}

const binary = findBinary();
const args = process.argv.slice(2);

if (binary) {
  const child = spawn(binary, args, { stdio: 'inherit' });
  child.on('exit', (code) => {
    process.exit(code || 0);
  });
} else {
  // Local fallback to cargo run
  const compilerDir = path.join(__dirname, '..', 'compiler');
  if (fs.existsSync(path.join(compilerDir, 'Cargo.toml'))) {
    const child = spawn('cargo', ['run', '--quiet', '--', ...args], {
      cwd: compilerDir,
      stdio: 'inherit',
    });
    child.on('exit', (code) => {
      process.exit(code || 0);
    });
  } else {
    console.error('Error: No se encontró el binario compilado de linkc ni una instalación de Rust/Cargo disponible.');
    console.error('Visita https://github.com/charlessonamericantrading/link.ai para instrucciones de instalación.');
    process.exit(1);
  }
}
