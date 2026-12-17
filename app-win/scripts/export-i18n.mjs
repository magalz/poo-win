#!/usr/bin/env node
// Exports the Swift string catalogs (app/Resources/*.xcstrings) to flat JSON bundles keyed by
// the English source string. Windows-only strings live separately in src/i18n/windows/.
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(here, '..', '..');
const resources = join(repoRoot, 'app', 'Resources');
const outDir = join(here, '..', 'src', 'i18n', 'locales');

export const LOCALES = ['en', 'de', 'es', 'fr', 'it', 'ja', 'ko', 'pt-BR', 'ru', 'zh-Hans', 'zh-Hant'];
export const CATALOGS = [
  { file: 'Localizable.xcstrings', name: 'app' },
  { file: 'Core.xcstrings', name: 'core' },
];

function extract(entry, locale) {
  const localization = entry?.localizations?.[locale];
  if (!localization) return undefined;
  const unit = localization.stringUnit;
  if (unit && typeof unit.value === 'string') return unit.value;
  const plural = localization.variations?.plural;
  if (plural) {
    const forms = {};
    for (const [category, value] of Object.entries(plural)) {
      const text = value?.stringUnit?.value;
      if (typeof text === 'string') forms[category] = text;
    }
    if (Object.keys(forms).length > 0) return forms;
  }
  return undefined;
}

function readCatalog(file) {
  return JSON.parse(readFileSync(join(resources, file), 'utf8')).strings ?? {};
}

export function buildBundles() {
  const catalogs = CATALOGS.map((c) => ({ name: c.name, strings: readCatalog(c.file) }));
  const bundles = {};
  const stats = {};
  for (const locale of LOCALES) {
    const bundle = {};
    for (const catalog of catalogs) {
      let count = 0;
      for (const [key, entry] of Object.entries(catalog.strings)) {
        if (key === '') continue;
        if (Object.prototype.hasOwnProperty.call(bundle, key)) continue;
        let value;
        if (locale === 'en') {
          value = extract(entry, 'en');
          if (typeof value !== 'string' && !(value && typeof value === 'object')) value = key;
        } else {
          value = extract(entry, locale);
        }
        if (value === undefined || value === '') continue;
        bundle[key] = value;
        count += 1;
      }
      stats[`${locale}/${catalog.name}`] = count;
    }
    bundles[locale] = Object.fromEntries(Object.entries(bundle).sort(([a], [b]) => a.localeCompare(b)));
  }
  return { bundles, stats };
}

const { bundles, stats } = buildBundles();
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  mkdirSync(outDir, { recursive: true });
  for (const locale of LOCALES) {
    writeFileSync(join(outDir, `${locale}.json`), `${JSON.stringify(bundles[locale], null, 2)}\n`, 'utf8');
  }
  for (const locale of LOCALES) {
    console.log(`${locale}: ${Object.keys(bundles[locale]).length} strings`);
  }
  console.log(`Wrote ${LOCALES.length} locale files to ${outDir}`);
  console.log(stats);
}
