// Le prove del frontend leggono i testi dell'interfaccia (in italiano) dai file .ftl, come fa
// `locales.js` nel pacchetto. Si importa per primo nei file di prova.
import { readFileSync } from 'node:fs';
import { setLocales } from '../src/i18n.js';

const read = (lang) => ['interfaccia', 'web'].map((f) => readFileSync(new URL(`../../locales/${lang}/${f}.ftl`, import.meta.url), 'utf8')).join('\n');
setLocales({ it: read('it'), en: read('en') }, 'it');
