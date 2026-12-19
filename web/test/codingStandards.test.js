import assert from 'node:assert/strict';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const srcRoot = join(dirname(fileURLToPath(import.meta.url)), '../src');

function walkFiles(dir, pattern) {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return walkFiles(path, pattern);
    return pattern.test(name) ? [path] : [];
  });
}

test('web/src never calls browser native window.confirm', () => {
  const hits = walkFiles(srcRoot, /\.(svelte|js)$/).flatMap((path) => {
    const lines = readFileSync(path, 'utf8').split('\n');
    return lines.flatMap((line, index) =>
      /\bwindow\.confirm\s*\(|\bglobalThis\.confirm\s*\(|(?<!\.)\bconfirm\s*\((?![^)]*\)\s*\{)/.test(
        line,
      )
        ? [`${relative(srcRoot, path)}:${index + 1}: ${line.trim()}`]
        : [],
    );
  });

  assert.deepEqual(hits, []);
});

test('web/src uses canonical template inheritance terminology from CONTEXT.md', () => {
  const bannedTerms = ['变体模板', '父配置', '子配置', '母模板', '补丁模板', '覆写模板'];
  const pattern = new RegExp(bannedTerms.join('|'));

  const hits = walkFiles(srcRoot, /\.(svelte|js)$/).flatMap((path) => {
    const lines = readFileSync(path, 'utf8').split('\n');
    return lines.flatMap((line, index) =>
      pattern.test(line) ? [`${relative(srcRoot, path)}:${index + 1}: ${line.trim()}`] : [],
    );
  });

  assert.deepEqual(hits, []);
});

test('Svelte components delegate /api calls to store.svelte.js (except rulesets)', () => {
  const hits = walkFiles(srcRoot, /\.svelte$/).flatMap((path) => {
    const rel = relative(srcRoot, path);
    if (rel === 'views/RuleSetsEditor.svelte') return [];
    const lines = readFileSync(path, 'utf8').split('\n');
    return lines.flatMap((line, index) =>
      /\bfetch\s*\(/.test(line) ? [`${rel}:${index + 1}: ${line.trim()}`] : [],
    );
  });

  assert.deepEqual(hits, []);
});

test('views import WHOLE_OVERRIDE_MODULES from templateOverlay.js instead of duplicating lists', () => {
  const viewsDir = join(srcRoot, 'views');
  const hits = walkFiles(viewsDir, /\.svelte$/).flatMap((path) => {
    const content = readFileSync(path, 'utf8');
    if (
      /['"]ntp['"][\s\S]{0,80}['"]certificate['"][\s\S]{0,80}['"]services['"]/.test(content) ||
      /['"]node_groups['"]\s*,\s*['"]policy_groups['"]\s*,\s*['"]rule_sets['"]/.test(content)
    ) {
      return [relative(srcRoot, path)];
    }
    return [];
  });

  assert.deepEqual(hits, []);
});

test('views rely on templateOverlay.js seam helpers instead of raw canonical or base rule primitives', () => {
  const viewsDir = join(srcRoot, 'views');
  const forbidden =
    /\b(?:canonicalJsonKey|canonicalizeJson|canonicalJsonEqual|getBaseRulesForScope|isBaseRuleSuppressed)\b/;
  const hits = walkFiles(viewsDir, /\.svelte$/).flatMap((path) => {
    const lines = readFileSync(path, 'utf8').split('\n');
    return lines.flatMap((line, index) =>
      forbidden.test(line) ? [`${relative(srcRoot, path)}:${index + 1}: ${line.trim()}`] : [],
    );
  });

  assert.deepEqual(hits, []);
});
