import assert from 'node:assert/strict';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const srcRoot = join(dirname(fileURLToPath(import.meta.url)), '../src');

function sourceFiles(dir) {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return sourceFiles(path);
    return /\.(css|svelte|js)$/.test(name) ? [path] : [];
  });
}

function read(name) {
  return readFileSync(join(srcRoot, name), 'utf8');
}

test('console surface uses light slate page, single brand primary action, and brand focus ring', () => {
  const css = read('app.css');
  const app = read('App.svelte');

  assert.match(css, /color-scheme:\s*light/i);
  assert.match(css, /background-color:\s*#f8fafc/i);
  assert.match(css, /color:\s*#0f172a/i);
  assert.match(app, /bg-slate-50/);
  assert.match(css, /\.btn-primary\s*\{[^}]*background:\s*#2563eb/i);
  assert.match(css, /\.btn-primary\s*\{[^}]*color:\s*#ffffff/i);
  assert.match(css, /outline:\s*2px solid #2563eb/i);
});

test('console surface avoids decorative gradients, heavy shadows, and pure black text', () => {
  const hits = sourceFiles(srcRoot).flatMap((path) => {
    const lines = readFileSync(path, 'utf8').split('\n');
    return lines.flatMap((line, index) =>
      /\bshadow-(md|lg|xl|2xl)\b|\bbg-gradient-to-|\btext-black\b|#000000\b/i.test(line)
        ? [`${relative(srcRoot, path)}:${index + 1}: ${line.trim()}`]
        : [],
    );
  });

  assert.deepEqual(hits, []);
});

test('console surface defines brand palette tokens on light theme', () => {
  const css = read('app.css');
  assert.match(css, /--color-brand-600:\s*#2563eb/i);
  assert.match(css, /--color-brand-700:\s*#1d4ed8/i);
  assert.match(css, /--color-brand-50:\s*#eff6ff/i);
});

test('navbar includes exit buttons for both mobile and desktop viewports', () => {
  const navbar = read('components/Navbar.svelte');
  assert.match(navbar, /btn-icon\s+md:hidden/);
  assert.match(navbar, /btn-icon\s+hidden\s+md:inline-flex/);
});

test('component classes are defined in @layer components so utilities can override display', () => {
  const css = read('app.css');
  assert.match(css, /@layer\s+components\s*\{[\s\S]*\.btn\s*\{/);
  assert.match(css, /@layer\s+base\s*\{[\s\S]*input:focus-visible\s*\{/);
  assert.match(css, /\.field-group:has\(input:focus-visible\)/);
  assert.match(css, /\.field-group\s+input:focus-visible\s*\{\s*outline:\s*none;/);
});

test('top-level creation actions use primary CTA style for clear visual focus', () => {
  const sources = read('views/SourceManager.svelte');
  const tplGrid = read('components/TemplateCardGrid.svelte');
  const profiles = read('views/ProfileView.svelte');

  assert.match(sources, /onclick=\{openCreate\}[^>]*class="[^"]*btn-primary/);
  assert.match(tplGrid, /onclick=\{\(\)\s*=>\s*onCreateTemplate\(\)\}[\s\S]*?btn-primary/);
  assert.match(profiles, /onclick=\{openCreate\}[^>]*class="[^"]*btn-primary/);
});

test('console surface restricts Tailwind color utilities to approved semantic palette families', () => {
  const disallowed =
    /\b(?:bg|text|border|ring|outline|divide|fill|stroke|accent|from|to|via)-(?:sky|blue|indigo|cyan|violet|purple|fuchsia|pink|orange|lime|teal|yellow|green|red|gray|zinc|neutral|stone)-/;
  const hits = sourceFiles(srcRoot).flatMap((path) => {
    const lines = readFileSync(path, 'utf8').split('\n');
    return lines.flatMap((line, index) =>
      disallowed.test(line) ? [`${relative(srcRoot, path)}:${index + 1}: ${line.trim()}`] : [],
    );
  });

  assert.deepEqual(hits, []);
});
