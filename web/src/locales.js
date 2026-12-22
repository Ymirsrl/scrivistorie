// I testi dell'interfaccia incorporati nel pacchetto (esbuild li carica come testo) e la lingua
// della pagina, decisa dal server. Si importa per primo (main.js, captcha.js): i moduli che
// seguono trovano i testi già caricati. Il frontend usa `interfaccia.ftl` (i testi comuni con
// le pagine del server) e `web.ftl`.
import { setLocales } from './i18n.js';
import itInterfaccia from '../../locales/it/interfaccia.ftl';
import itWeb from '../../locales/it/web.ftl';
import enInterfaccia from '../../locales/en/interfaccia.ftl';
import enWeb from '../../locales/en/web.ftl';

/** I testi dei pacchetti di lingua e l'elenco delle lingue, scritti dal server nella pagina. */
function uiTexts() {
  try {
    return JSON.parse(document.getElementById('ui-texts')?.textContent || 'null') || undefined;
  } catch (_) {
    return undefined;
  }
}

const extra = uiTexts();
setLocales({ it: `${itInterfaccia}\n${itWeb}`, en: `${enInterfaccia}\n${enWeb}` }, (extra && extra.tag) || (document.documentElement.lang || 'it').split('-')[0], extra);
