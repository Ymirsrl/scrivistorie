(()=>{var L=class{constructor(e){this.value=e}valueOf(){return this.value}},b=class extends L{constructor(e="???"){super(e)}toString(e){return`{${this.value}}`}},x=class extends L{constructor(e,t={}){super(e),this.opts=t}toString(e){if(e)try{return e.memoizeIntlObject(Intl.NumberFormat,this.opts).format(this.value)}catch(t){e.reportError(t)}return this.value.toString(10)}},P=class o extends L{static supportsValue(e){if(typeof e=="number"||e instanceof Date)return!0;if(e instanceof L)return o.supportsValue(e.valueOf());if("Temporal"in globalThis){let t=globalThis.Temporal;if(e instanceof t.Instant||e instanceof t.PlainDateTime||e instanceof t.PlainDate||e instanceof t.PlainMonthDay||e instanceof t.PlainTime||e instanceof t.PlainYearMonth)return!0}return!1}constructor(e,t={}){e instanceof o?(t={...e.opts,...t},e=e.value):e instanceof L&&(e=e.valueOf()),typeof e=="object"&&"calendarId"in e&&t.calendar===void 0&&(t={...t,calendar:e.calendarId}),super(e),this.opts=t}[Symbol.toPrimitive](e){return e==="string"?this.toString():this.toNumber()}toNumber(){let e=this.value;if(typeof e=="number")return e;if(e instanceof Date)return e.getTime();if("epochMilliseconds"in e)return e.epochMilliseconds;if("toZonedDateTime"in e)return e.toZonedDateTime("UTC").epochMilliseconds;throw new TypeError("Unwrapping a non-number value as a number")}toString(e){if(e)try{return e.memoizeIntlObject(Intl.DateTimeFormat,this.opts).format(this.value)}catch(t){e.reportError(t)}return typeof this.value=="number"||this.value instanceof Date?new Date(this.value).toISOString():this.value.toString()}};var we=100,oo="\u2068",to="\u2069";function io(o,e,t){if(t===e||t instanceof x&&e instanceof x&&t.value===e.value)return!0;if(e instanceof x&&typeof t=="string"){let n=o.memoizeIntlObject(Intl.PluralRules,e.opts).select(e.value);if(t===n)return!0}return!1}function ve(o,e,t){return e[t]?j(o,e[t].value):(o.reportError(new RangeError("No default")),new b)}function ie(o,e){let t=[],n=Object.create(null);for(let r of e)r.type==="narg"?n[r.name]=G(o,r.value):t.push(G(o,r));return{positional:t,named:n}}function G(o,e){switch(e.type){case"str":return e.value;case"num":return new x(e.value,{minimumFractionDigits:e.precision});case"var":return ao(o,e);case"mesg":return no(o,e);case"term":return ro(o,e);case"func":return so(o,e);case"select":return lo(o,e);default:return new b}}function ao(o,{name:e}){let t;if(o.params)if(Object.prototype.hasOwnProperty.call(o.params,e))t=o.params[e];else return new b(`$${e}`);else if(o.args&&Object.prototype.hasOwnProperty.call(o.args,e))t=o.args[e];else return o.reportError(new ReferenceError(`Unknown variable: $${e}`)),new b(`$${e}`);if(t instanceof L)return t;switch(typeof t){case"string":return t;case"number":return new x(t);case"object":if(P.supportsValue(t))return new P(t);default:return o.reportError(new TypeError(`Variable type not supported: $${e}, ${typeof t}`)),new b(`$${e}`)}}function no(o,{name:e,attr:t}){let n=o.bundle._messages.get(e);if(!n)return o.reportError(new ReferenceError(`Unknown message: ${e}`)),new b(e);if(t){let r=n.attributes[t];return r?j(o,r):(o.reportError(new ReferenceError(`Unknown attribute: ${t}`)),new b(`${e}.${t}`))}return n.value?j(o,n.value):(o.reportError(new ReferenceError(`No value: ${e}`)),new b(e))}function ro(o,{name:e,attr:t,args:n}){let r=`-${e}`,s=o.bundle._terms.get(r);if(!s)return o.reportError(new ReferenceError(`Unknown term: ${r}`)),new b(r);if(t){let v=s.attributes[t];if(v){o.params=ie(o,n).named;let q=j(o,v);return o.params=null,q}return o.reportError(new ReferenceError(`Unknown attribute: ${t}`)),new b(`${r}.${t}`)}o.params=ie(o,n).named;let u=j(o,s.value);return o.params=null,u}function so(o,{name:e,args:t}){let n=o.bundle._functions[e];if(!n)return o.reportError(new ReferenceError(`Unknown function: ${e}()`)),new b(`${e}()`);if(typeof n!="function")return o.reportError(new TypeError(`Function ${e}() is not callable`)),new b(`${e}()`);try{let r=ie(o,t);return n(r.positional,r.named)}catch(r){return o.reportError(r),new b(`${e}()`)}}function lo(o,{selector:e,variants:t,star:n}){let r=G(o,e);if(r instanceof b)return ve(o,t,n);for(let s of t){let u=G(o,s.key);if(io(o,r,u))return j(o,s.value)}return ve(o,t,n)}function ae(o,e){if(o.dirty.has(e))return o.reportError(new RangeError("Cyclic reference")),new b;o.dirty.add(e);let t=[],n=o.bundle._useIsolating&&e.length>1;for(let r of e){if(typeof r=="string"){t.push(o.bundle._transform(r));continue}if(o.placeables++,o.placeables>we)throw o.dirty.delete(e),new RangeError(`Too many placeables expanded: ${o.placeables}, max allowed is ${we}`);n&&t.push(oo),t.push(G(o,r).toString(o)),n&&t.push(to)}return o.dirty.delete(e),t.join("")}function j(o,e){return typeof e=="string"?o.bundle._transform(e):ae(o,e)}var Q=class{constructor(e,t,n){this.dirty=new WeakSet,this.params=null,this.placeables=0,this.bundle=e,this.errors=t,this.args=n}reportError(e){if(!this.errors||!(e instanceof Error))throw e;this.errors.push(e)}memoizeIntlObject(e,t){let n=this.bundle._intls.get(e);n||(n={},this.bundle._intls.set(e,n));let r=JSON.stringify(t);return n[r]||(n[r]=new e(this.bundle.locales,t)),n[r]}};function ne(o,e){let t=Object.create(null);for(let[n,r]of Object.entries(o))e.includes(n)&&(t[n]=r.valueOf());return t}var fe=["unitDisplay","currencyDisplay","useGrouping","minimumIntegerDigits","minimumFractionDigits","maximumFractionDigits","minimumSignificantDigits","maximumSignificantDigits"];function ye(o,e){let t=o[0];if(t instanceof b)return new b(`NUMBER(${t.valueOf()})`);if(t instanceof x)return new x(t.valueOf(),{...t.opts,...ne(e,fe)});if(t instanceof P)return new x(t.toNumber(),{...ne(e,fe)});throw new TypeError("Invalid argument to NUMBER")}var co=["dateStyle","timeStyle","fractionalSecondDigits","dayPeriod","hour12","weekday","era","year","month","day","hour","minute","second","timeZoneName"];function be(o,e){let t=o[0];if(t instanceof b)return new b(`DATETIME(${t.valueOf()})`);if(t instanceof P||t instanceof x)return new P(t,ne(e,co));throw new TypeError("Invalid argument to DATETIME")}var $e=new Map;function ze(o){let e=Array.isArray(o)?o.join(" "):o,t=$e.get(e);return t===void 0&&(t=new Map,$e.set(e,t)),t}var W=class{constructor(e,{functions:t,useIsolating:n=!0,transform:r=s=>s}={}){this._terms=new Map,this._messages=new Map,this.locales=Array.isArray(e)?e:[e],this._functions={NUMBER:ye,DATETIME:be,...t},this._useIsolating=n,this._transform=r,this._intls=ze(e)}hasMessage(e){return this._messages.has(e)}getMessage(e){return this._messages.get(e)}addResource(e,{allowOverrides:t=!1}={}){let n=[];for(let r=0;r<e.body.length;r++){let s=e.body[r];if(s.id.startsWith("-")){if(t===!1&&this._terms.has(s.id)){n.push(new Error(`Attempt to override an existing term: "${s.id}"`));continue}this._terms.set(s.id,s)}else{if(t===!1&&this._messages.has(s.id)){n.push(new Error(`Attempt to override an existing message: "${s.id}"`));continue}this._messages.set(s.id,s)}}return n}formatPattern(e,t=null,n=null){if(typeof e=="string")return this._transform(e);let r=new Q(this,n,t);try{return ae(r,e).toString(r)}catch(s){if(r.errors&&s instanceof Error)return r.errors.push(s),new b().toString(r);throw s}}};var re=/^(-?[a-zA-Z][\w-]*) *= */gm,ke=/\.([a-zA-Z][\w-]*) *= */y,po=/\*?\[/y,se=/(-?[0-9]+(?:\.([0-9]+))?)/y,mo=/([a-zA-Z][\w-]*)/y,Se=/([$-])?([a-zA-Z][\w-]*)(?:\.([a-zA-Z][\w-]*))?/y,uo=/^[A-Z][A-Z0-9_-]*$/,K=/([^{}\n\r]+)/y,ho=/([^\\"\n\r]*)/y,Te=/\\([\\"])/y,qe=/\\u([a-fA-F0-9]{4})|\\U([a-fA-F0-9]{6})/y,go=/^\n+/,Ce=/ +$/,wo=/ *\r?\n/g,vo=/( *)$/,fo=/{\s*/y,xe=/\s*}/y,yo=/\[\s*/y,bo=/\s*] */y,$o=/\s*\(\s*/y,zo=/\s*->\s*/y,ko=/\s*:\s*/y,So=/\s*,?\s*/y,To=/\s+/y,H=class{constructor(e){this.body=[],re.lastIndex=0;let t=0;for(;;){let l=re.exec(e);if(l===null)break;t=re.lastIndex;try{this.body.push(q(l[1]))}catch(c){if(c instanceof SyntaxError)continue;throw c}}function n(l){return l.lastIndex=t,l.test(e)}function r(l,c){if(e[t]===l)return t++,!0;if(c)throw new c(`Expected ${l}`);return!1}function s(l,c){if(n(l))return t=l.lastIndex,!0;if(c)throw new c(`Expected ${l.toString()}`);return!1}function u(l){l.lastIndex=t;let c=l.exec(e);if(c===null)throw new SyntaxError(`Expected ${l.toString()}`);return t=l.lastIndex,c}function v(l){return u(l)[1]}function q(l){let c=z(),f=E();if(c===null&&Object.keys(f).length===0)throw new SyntaxError("Expected message value or attributes");return{id:l,value:c,attributes:f}}function E(){let l=Object.create(null);for(;n(ke);){let c=v(ke),f=z();if(f===null)throw new SyntaxError("Expected attribute value");l[c]=f}return l}function z(){let l;if(n(K)&&(l=v(K)),e[t]==="{"||e[t]==="}")return D(l?[l]:[],1/0);let c=C();return c?l?D([l,c],c.length):(c.value=N(c.value,go),D([c],c.length)):l?N(l,Ce):null}function D(l=[],c){for(;;){if(n(K)){l.push(v(K));continue}if(e[t]==="{"){l.push(k());continue}if(e[t]==="}")throw new SyntaxError("Unbalanced closing brace");let S=C();if(S){l.push(S),c=Math.min(c,S.length);continue}break}let f=l.length-1,p=l[f];typeof p=="string"&&(l[f]=N(p,Ce));let m=[];for(let S of l)S instanceof J&&(S=S.value.slice(0,S.value.length-c)),S&&m.push(S);return m}function k(){s(fo,SyntaxError);let l=T();if(s(xe))return l;if(s(zo)){let c=I();return s(xe,SyntaxError),{type:"select",selector:l,...c}}throw new SyntaxError("Unclosed placeable")}function T(){if(e[t]==="{")return k();if(n(Se)){let[,l,c,f=null]=u(Se);if(l==="$")return{type:"var",name:c};if(s($o)){let p=O();if(l==="-")return{type:"term",name:c,attr:f,args:p};if(uo.test(c))return{type:"func",name:c,args:p};throw new SyntaxError("Function names must be all upper-case")}return l==="-"?{type:"term",name:c,attr:f,args:[]}:{type:"mesg",name:c,attr:f}}return h()}function O(){let l=[];for(;;){switch(e[t]){case")":return t++,l;case void 0:throw new SyntaxError("Unclosed argument list")}l.push(A()),s(So)}}function A(){let l=T();return l.type!=="mesg"?l:s(ko)?{type:"narg",name:l.name,value:h()}:l}function I(){let l=[],c=0,f;for(;n(po);){r("*")&&(f=c);let p=w(),m=z();if(m===null)throw new SyntaxError("Expected variant value");l[c++]={key:p,value:m}}if(c===0)return null;if(f===void 0)throw new SyntaxError("Expected default variant");return{variants:l,star:f}}function w(){s(yo,SyntaxError);let l;return n(se)?l=g():l={type:"str",value:v(mo)},s(bo,SyntaxError),l}function h(){if(n(se))return g();if(e[t]==='"')return d();throw new SyntaxError("Invalid expression")}function g(){let[,l,c=""]=u(se),f=c.length;return{type:"num",value:parseFloat(l),precision:f}}function d(){r('"',SyntaxError);let l="";for(;;){if(l+=v(ho),e[t]==="\\"){l+=y();continue}if(r('"'))return{type:"str",value:l};throw new SyntaxError("Unclosed string literal")}}function y(){if(n(Te))return v(Te);if(n(qe)){let[,l,c]=u(qe),f=parseInt(l||c,16);return f<=55295||57344<=f?String.fromCodePoint(f):"\uFFFD"}throw new SyntaxError("Unknown escape sequence")}function C(){let l=t;switch(s(To),e[t]){case".":case"[":case"*":case"}":case void 0:return!1;case"{":return F(e.slice(l,t))}return e[t-1]===" "?F(e.slice(l,t)):!1}function N(l,c){return l.replace(c,"")}function F(l){let c=l.replace(wo,`
`),f=vo.exec(l)[1].length;return new J(c,f)}}},J=class{constructor(e,t){this.value=e,this.length=t}};var V="it",Ie=[["it","Italiano"],["en","English"]],qo="cs_lang",M=new Map,U=new Map,R=V,Co=Ie,Ae=(o,e)=>{let t=new W(o,{useIsolating:!1}),n=t.addResource(new H(e));return n.length&&console.warn(`${o}.ftl:`,n),t};function Ee(o,e,t){M.clear(),U.clear();for(let[r,s]of Object.entries(o))M.set(r,Ae(r,s));let n=t&&t.fonti||{};for(let[r,s]of Object.entries(n))U.set(r,Ae(r,s));Co=t&&Array.isArray(t.lingue)&&t.lingue.length?t.lingue:Ie,R=M.has(e)||U.has(e)?e:e&&e!==V&&M.has("en")?"en":V}function le(){return R}function xo(){return[...R===V?[U.get(R),M.get(R)]:R==="en"?[U.get("en"),M.get("en")]:[U.get(R),U.get("en"),M.get("en")],M.get(V)].filter(Boolean)}function a(o,e){let[t,n]=o.split(".");for(let r of xo()){let s=r.getMessage(t),u=s&&(n?s.attributes[n]:s.value);if(u)return r.formatPattern(u,e||null,[])}return o}function Ao(o){document.cookie=`${qo}=${encodeURIComponent(o)}; path=/; max-age=31536000; samesite=lax`,location.reload()}function Ne(){for(let o of document.querySelectorAll("[data-ui-lang]"))o.setAttribute("aria-checked",String(o.dataset.uiLang===R));document.addEventListener("click",o=>{let e=o.target.closest("[data-ui-lang]");e&&e.dataset.uiLang!==R&&Ao(e.dataset.uiLang)})}var De=`# Testi dell'interfaccia di Scrivistorie, in italiano: il riferimento per le altre lingue.
# Formato Fluent (https://projectfluent.org), comune al server e al frontend (docs/lingua.md).
# Un identificativo per messaggio; \`{ $nome }\` sono gli argomenti; i plurali con \`{ $n -> \u2026 }\`.
# Le prove (\`cargo test -p cs-web i18n\`) controllano che en.ftl abbia gli stessi messaggi e che
# quelli usati nei modelli e nel frontend esistano.


## Menu

folder-badge-title = Cartella di lavoro: { $path } \u2014 clic per cambiarla
empty-link-hint = Nel testo, scrivi <kbd>[[</kbd> per collegare un personaggio, un luogo o qualsiasi altro elemento.
lang-ui = Lingua dell'interfaccia
lang-unofficial = (non ufficiale)
menu-home = Pagina iniziale (tutti gli spazi)
menu-folders = Cartelle di lavoro\u2026
menu-schema = Tipi e campi\u2026
menu-sync = Sincronizzazione\u2026
menu-sync-search-title = Prova subito il server di sincronizzazione (da solo riprova ogni due minuti, se all'avvio non rispondeva)
menu-sync-search = Cerca il server
menu-keyring = Portachiavi\u2026
menu-lock-all = Blocca gli spazi cifrati
menu-users = Utenti\u2026
menu-shutdown = Spegni Scrivistorie\u2026
menu-file = File
menu-new-object = Nuovo elemento\u2026
menu-new-space = Nuovo spazio\u2026
menu-import-markdown = Importa una cartella Markdown\u2026
menu-import-package-title = Un file .scst esportato da un altro spazio
menu-import-package = Importa un pacchetto Scrivistorie\u2026
menu-export = Esporta il documento attivo\u2026
menu-git-title = Tutti gli spazi in un repository git, con la cronologia; o gli spazi di un archivio rimessi qui
menu-git = Archivio git\u2026
menu-templates-title = L'aspetto del PDF: crea e modifica i modelli, con l'anteprima, e aggiungi caratteri
menu-templates = Modelli di impaginazione\u2026
menu-save-version = Salva una versione del documento attivo\u2026
menu-history = Cronologia e versioni del documento attivo\u2026
menu-edit = Modifica
menu-undo = Annulla
menu-redo = Ripeti
menu-find = Cerca nel documento
menu-replace = Cerca e sostituisci
menu-view = Vista
menu-toggle-left = Mostra o nascondi la colonna sinistra
menu-toggle-right = Mostra o nascondi i dettagli
menu-split-right = Dividi a destra
menu-split-down = Dividi sotto
menu-graph = Grafo dell'elemento
menu-graph-space = Grafo dello spazio
menu-timeline-title = Le scene e i paragrafi con una data della storia, in ordine sul calendario
menu-timeline = Linea del tempo
menu-cartella-title = Quanti caratteri (spazi inclusi) vale una cartella editoriale nei conteggi del testo
menu-cartella = Caratteri per cartella\u2026
menu-authors-title = Colora i blocchi secondo chi li ha scritti (nei documenti che puoi modificare)
menu-authors = Mostra gli autori
menu-width-narrow = Pagina stretta
menu-width-medium = Pagina media
menu-width-full = Pagina piena (tutto il pannello)
menu-theme-auto = Tema automatico (come il sistema)
menu-theme-light = Tema chiaro
menu-theme-dark = Tema scuro
menu-ai-new-title = Un dialogo con l'AI accanto al testo aperto
menu-ai-new = Nuovo dialogo
menu-ai-list = Dialoghi dello spazio\u2026
menu-ai-instructions-title = Istruzioni che valgono per tutti i dialoghi dello spazio
menu-ai-instructions = Istruzioni dello spazio\u2026
menu-ai-usage-title = Chiamate, token e costi, per spazio e per giorno
menu-ai-usage = Consumi\u2026
menu-ai-settings = Impostazioni dell'AI\u2026
menu-categories = Categorie
menu-categories-manage-title = Crea l'albero delle categorie: le tue, e quelle pubbliche se amministri
menu-categories-manage = Gestisci le categorie\u2026
menu-categories-browse = Sfoglia per categorie e tag
menu-spaces = Spazi
menu-spaces-list = Elenco degli spazi
menu-search = Cerca
theme-toggle-title = Cambia tema
logout = Esci
user-title = Utente
tab-tree = Albero
tab-types = Tipi
tab-search = Ricerca
new-space-button = + Nuovo spazio
search-placeholder = Cerca nei testi e nei titoli\u2026
empty-open = Apri un elemento dall'albero, oppure creane uno nuovo.
details-empty = Nessun documento attivo.

## Finestre

schema-title = Tipi e campi
close = Chiudi
new-object-title = Nuovo elemento
inside = Dentro:
type = Tipo
other-type = Altro\u2026
type-name = Nome del tipo
type-name-placeholder = per esempio: fazione
title = Titolo
cancel = Annulla
create = Crea
export-title = Esporta
export-item = Elemento:
export-what = Cosa esportare
export-scope-tree = L'elemento con tutti i figli (per esempio un romanzo intero)
export-scope-single = Solo questo elemento
export-with-children = Con i figli
export-toc = Indice dei capitoli e delle sezioni con un titolo
export-one-file = Un file unico
export-split = Un file per ogni figlio, raccolti in un archivio .zip
export-split-hint = Con un file per figlio, ognuno \xE8 un documento a s\xE9 (per esempio un racconto per file); il testo dell'elemento, se c'\xE8, ha un file suo.
export-format = Formato
export-fmt-docx = Word (.docx), per InDesign e Word: testo, struttura e stili
export-fmt-odt = OpenDocument (ODT)
export-fmt-epub = EPUB (.epub), libro elettronico
export-fmt-html = HTML (.html), una pagina web
export-fmt-tex = LaTeX (.tex), da compilare con pdfLaTeX, XeLaTeX o LuaLaTeX
export-fmt-typ = Typst (.typ), il sorgente del PDF
export-fmt-scst = Pacchetto Scrivistorie (.scst), da importare in un altro spazio
export-package-note = Gli elementi nel formato di Scrivistorie, con campi, relazioni e immagini, <strong>non cifrati</strong>: si importano in un altro spazio con \xABImporta un pacchetto Scrivistorie\u2026\xBB (menu \u22EE dello spazio). Il file si legge con qualsiasi editor di testo: se lo spazio \xE8 cifrato, tienilo al sicuro e cancellalo dopo l'uso.
export-template = Modello di pagina
export-templates-title = Crea o modifica i modelli, con l'anteprima
export-templates = Modelli\u2026
export-contents = Contenuti da esportare
export-contents-hint = Senza spunta, gli elementi di quel tipo non si esportano, con tutto ci\xF2 che contengono.
export-titles = Titoli da stampare
export-titles-hint = Per i tipi senza spunta si stampa solo il testo; tra due elementi di seguito c'\xE8 un cambio di scena.
export-metadata = Metadati in testa (titolo e campi, utile per Pandoc)
import-title = Importa
import-hint = Una cartella di file Markdown, per esempio l'esportazione di SiYuan, Obsidian o Tolaria. Ogni cartella diventa un elemento e i file e le cartelle al suo interno i suoi figli; <code>Nome.md</code> accanto alla cartella <code>Nome</code> ne \xE8 il testo.
import-pick-folder = Scegli una cartella\u2026
import-pick-files = oppure dei file .md\u2026
import-untick = Togli la spunta a ci\xF2 che non vuoi importare.
import-folders = Cartelle
import-split = Dividere i file
import-split-at = Dividi ogni file
import-split-no = No
import-split-heading = a ogni titolo { $n }
import-split-scene = a ogni cambio di scena
import-split-type = Tipo dei pezzi
import-split-type-auto = Il primo figlio previsto per i file
import-split-hint = Ogni pezzo diventa un figlio del suo file; il testo prima del primo stacco resta nel file.
import-fields = Campi dall'intestazione dei file
import-fields-hint = Un campo del tipo scelto per i file riceve i valori convertiti al suo genere (date e numeri anche all'italiana, le scelte per nome); quelli che non si convertono restano come testo, da correggere. \xABCampo nuovo\xBB lo aggiunge al tipo con il genere indovinato dai valori. Le date generate dal programma di partenza di solito non servono.
import-where = Dove
import-new-space = In uno spazio nuovo
import-space-name = Nome dello spazio
import-existing = In uno spazio esistente
import-space = Spazio
import-inside = Dentro (facoltativo)
import-inside-placeholder = al primo livello, oppure cerca un elemento\u2026
import-wrap = Crea un elemento per la cartella
import-report = Cosa \xE8 stato convertito
new-space-title = Nuovo spazio
name = Nome
new-space-placeholder = Per esempio: Romanzi
new-space-encrypted = Cifrato
new-space-encrypted-note = (si apre con la password del portachiavi)
comment-title = Commento
comment-text = Testo
comment-placeholder = Scrivi il commento\u2026
comment-submit = Commenta

## Dettagli

det-readonly = Sola lettura: qui sei { $role ->
        [proprietario] proprietario
        [editor] editor
        [commentatore] commentatore
        [lettore] lettore
       *[other] { $role }
    }.
det-readonly-comment = Sola lettura: qui sei { $role ->
        [proprietario] proprietario
        [editor] editor
        [commentatore] commentatore
        [lettore] lettore
       *[other] { $role }
    }, puoi commentare.
det-image-replace = Sostituisci\u2026
det-image-choose = Scegli\u2026
det-invalid-title = Il valore nel file non rispetta il genere del campo ({ $kind }): correggilo qui
det-proposal = Proposta
det-proposes = propone
det-with-ai = con l'AI
det-clear-field = svuotare il campo
det-id-title = Identificativo dell'elemento: \xE8 anche il nome del suo file ({ $id }.json)
det-tag-remove-named = Togli il tag { $tag }
det-category-remove-named = Togli dalla categoria { $category }
det-adopt-title = Aggiungi \xAB{ $field }\xBB ai campi del tipo { $type } (come testo; poi puoi cambiarne il nome dal menu Tipi e campi)
det-modified = Modificato { $when }
det-modified-by = da { $who }
det-link-target-named = Elemento da collegare: { $relation }
det-confirm-limits = Per rispettare i limiti di \xAB{ $relation }\xBB:
det-missing = mancante
det-download-images = { $n ->
        [one] Scarica l'immagine esterna
       *[other] Scarica le { $n } immagini esterne
    }
det-open-suggestions = { $n ->
        [one] 1 suggerimento da decidere
       *[other] { $n } suggerimenti da decidere
    }
det-sugg-proposal = Proposta: { $action }
det-sugg-proposes = propone di { $action }
det-sugg-accepted = Accettato
det-sugg-rejected = Rifiutato
det-sugg-was-proposal = proposta di { $action }
det-sugg-proposed = proponeva di { $action }
det-with-ai-model = con l'AI ({ $model })
det-reopen = Riapri
det-note-resolved = \u2713 { $who } ha segnato come risolto
det-note-reopened = \u21BA { $who } ha riaperto
det-note-resolved-you = \u2713 Hai segnato come risolto
det-note-reopened-you = \u21BA Hai riaperto
det-resolve = Risolvi
untitled = senza titolo
det-in-trash = Nel cestino: si pu\xF2 leggere, ma per modificarlo va ripristinato (menu \u22EE nell'albero).
det-export = Esporta\u2026
det-graph-title = Il grafo di questo elemento: ci\xF2 che contiene e i suoi collegamenti, anche verso fuori
det-graph = Grafo
det-in-tree = Nell'albero
det-in-tree-title = Mostra dove sta nell'albero: apre lo spazio e i genitori e lo seleziona
det-properties = Propriet\xE0
det-type-title = Cambia il tipo: campi, relazioni e testo restano com'erano
det-custom-type-placeholder = nome del tipo, poi Invio
det-date-calendar = Calendario della data
det-date-calendar-title = In quale calendario \xE8 scritta la data
det-open-timeline = Apri la linea del tempo
det-image-remove = Togli
det-open-link = Apri il collegamento
det-invalid = valore non valido
det-accept = Accetta
det-reject = Rifiuta
det-withdraw-title = Cancella la proposta
det-withdraw = Ritira
det-timeline = Linea del tempo
det-copy-id = Copia l'id
det-alias = Alias
det-alias-placeholder = altri nomi, separati da virgole
det-alias-title = Nomi con cui l'elemento si trova nel menu [[ e si collega: John, Smith, il signor Smith
det-tags-title = I tuoi tag: li vedi solo tu
det-tags = Tag
det-tag-remove = Togli il tag
det-tag-add = aggiungi un tag
det-tag-new = Nuovo tag
det-tag-add-title = Invio per aggiungere; pi\xF9 tag separati da virgole
det-categories = Categorie
det-category-remove = Togli dalla categoria
det-category-add = Aggiungi una categoria
det-category-option = \uFF0B categoria\u2026
det-free-fields-title = Campi che lo schema del tipo non dichiara: restano come testo
det-free-fields = Altri campi
det-new-field = nuovo campo
det-value = valore
det-add = Aggiungi
det-stats = Conteggi del testo
det-chars = Caratteri (spazi inclusi)
det-chars-no-spaces = Caratteri (spazi esclusi)
det-words = Parole
det-pages = Cartelle editoriali
det-pages-title = Caratteri spazi inclusi diviso caratteri per cartella (Vista \u2192 Caratteri per cartella\u2026)
det-signed-title = Firma verificata: l'ha mandata davvero questa persona
det-unsigned-title = Questa versione non ha una firma verificata: non si pu\xF2 dire con certezza chi l'ha scritta
det-unsigned = (firma non verificata)
det-history-title = Versioni salvate e modifiche nel tempo: confronta e ripristina
det-history = Cronologia e versioni\u2026
det-move-here = Sposta qui
det-change = Cambia
det-link = Collega
det-new = Nuovo\u2026
det-relations = Relazioni
det-confirm = Conferma
det-replace = Sostituisci
det-rel-free-title = Relazione non dichiarata nello schema
det-rel-free = libera
det-broken-title = L'elemento non esiste pi\xF9
det-broken = riferimento rotto
det-in-trash-note = nel cestino
det-wrong-type-title = La relazione non prevede questo tipo
det-wrong-type = tipo non previsto
det-move-up = Sposta su
det-move-down = Sposta gi\xF9
det-unlink = Togli il collegamento
det-add-more = + Aggiungi a \xAB{ $rel }\xBB
det-other-relation = + Relazione
det-free-relation-option = Nome libero\u2026
det-relation-name-optional = nome della relazione (vuoto: collegamento)
det-relation-name-label = Nome della relazione
det-link-search = cerca l'elemento da collegare\u2026
det-link-target = Elemento da collegare
det-backlinks = Backlink
det-no-mentions = Nessun testo lo menziona.
det-outline = Struttura
det-no-headings = Nessun titolo nel testo.
det-drag-heading = Trascina per spostare il capitolo
det-images = Immagini
det-image-missing = Immagine mancante
det-download-images-title = Scarica da internet le immagini esterne mancanti
det-comments = Commenti e suggerimenti
det-accept-all = Accetta tutti
det-reject-all = Rifiuta tutti
det-no-comments = Nessun commento su questo documento: seleziona il testo e premi \u{1F4AC}.
det-detached-title = Il paragrafo commentato \xE8 stato cancellato o spostato: il commento resta qui con la citazione del testo
det-detached = Staccato: il testo commentato non c'\xE8 pi\xF9
det-open-created = Apri l'elemento creato
det-reply = Rispondi
det-withdraw-change = Ritira la modifica
det-open-dialog = Apri il dialogo
det-redo = Chiedi di rifarla
det-delete = Elimina
det-delete-confirm = Eliminare il commento e tutte le risposte?

## Prove

words-count = { $n ->
        [one] { $n } parola
       *[other] { $n } parole
    }

## Barra degli strumenti

tb-toolbar = Formattazione
tb-block = Tipo di paragrafo
tb-paragraph = Paragrafo
tb-heading-1 = Titolo 1
tb-heading-2 = Titolo 2
tb-heading-3 = Titolo 3
tb-undo = Annulla ({ $key })
tb-redo = Ripeti ({ $key })
tb-bold-label = G
tb-bold = Grassetto ({ $key })
tb-italic-label = C
tb-italic = Corsivo ({ $key })
tb-underline-label = S
tb-underline = Sottolineato ({ $key })
tb-shift = Maiusc+
tb-strike = Barrato ({ $key })
tb-highlight = Evidenziato
tb-code = Codice ({ $key })
tb-superscript = Apice
tb-subscript = Pedice
tb-bullet-list = Elenco puntato
tb-ordered-list = Elenco numerato
tb-blockquote = Citazione
tb-scene-break = Cambio di scena
tb-table = Tabella: inseriscila; dentro una tabella, righe, colonne e intestazione
tb-image = Immagine: scegli uno o pi\xF9 file (puoi anche trascinarli o incollarli nel testo)
tb-link = Collegamento web
tb-ref = Riferimento a un altro elemento: collega il testo selezionato, oppure scrivi [[ nel testo
tb-date = Data della storia del paragrafo: lo mette sulla linea del tempo
tb-comment = Commenta il testo selezionato
tb-ai = Azioni rapide dell'AI sulla selezione: correggi, riscrivi, traduci\u2026
tb-suggest = Modalit\xE0 revisione: le modifiche diventano suggerimenti da accettare o rifiutare
tb-find = Cerca nel documento ({ $key })
tb-width = Larghezza della pagina (clic per cambiarla)
tb-width-current = Larghezza della pagina: { $width } (clic per cambiarla)
width-narrow = stretta
width-medium = media
width-full = piena (tutto il pannello)
theme-to-light = Passa al tema chiaro
theme-to-dark = Passa al tema scuro
tb-row-above = Riga sopra
tb-row-below = Riga sotto
tb-col-left = Colonna a sinistra
tb-col-right = Colonna a destra
tb-header-row = Prima riga d'intestazione s\xEC/no
tb-delete-row = Elimina la riga
tb-delete-col = Elimina la colonna
tb-delete-table = Elimina la tabella

## Dettagli

sugg-withdrawn = Modifica ritirata.
sugg-rejected = Suggerimento rifiutato.
sugg-accepted = Suggerimento accettato.
sugg-field-changed = Il campo \xE8 cambiato
sugg-field-changed-question = { $message }. Accettare comunque il valore proposto?
sugg-accept-anyway = Accetta comunque
field-proposal-sent = Proposta inviata: la decide l'autore.
copied = Copiato: { $text }
not-copied = Non copiato: { $error }
field-when = Quando
field-when-help = La data nel calendario della storia: compare nella linea del tempo
field-lang = Lingua
field-lang-help = La lingua del testo: vale anche per gli elementi dentro, finch\xE9 uno non ne indica un'altra. Serve al controllo ortografico e alle esportazioni
field-lang-inherit-from = Eredita: { $lang } (da \xAB{ $from }\xBB)
field-lang-inherit = Eredita: { $lang }
field-lang-none = Non indicata (italiano)

## Date

month-1 = gennaio
month-2 = febbraio
month-3 = marzo
month-4 = aprile
month-5 = maggio
month-6 = giugno
month-7 = luglio
month-8 = agosto
month-9 = settembre
month-10 = ottobre
month-11 = novembre
month-12 = dicembre
date-dmy = { $d } { $month } { $y }
date-my = { $month } { $y }

## Albero

tree-trash-empty-space-title = Elimina per sempre gli elementi che vengono da \xAB{ $space }\xBB
tree-trash-space-deleted-title = Spazio eliminato: ripristinando un elemento lo spazio rinasce
tree-trash-space-title = Spazio da cui vengono questi elementi
tree-expand = Espandi
tree-new-inside = Nuovo elemento qui dentro
tree-more-actions = Altre azioni
tree-trash-empty = Il cestino \xE8 vuoto.
tree-trash-expiry = Gli elementi nel cestino si eliminano dopo 30 giorni.
tree-trash-empty-all = Svuota cestino
tree-space-deleted = spazio eliminato
tree-trash-empty-short = Svuota
tree-no-items = Ancora nessun elemento: creane uno con \xAB+ Nuovo\xBB.

## Albero

nav-locked-title = Spazio cifrato bloccato: clic per aprirlo
nav-toggle-title = Apri o chiudi lo spazio
nav-no-spaces = Nessuno spazio: creane uno con \xAB+ Nuovo spazio\xBB.
nav-locked = cifrato, bloccato
nav-unlocked = cifrato, aperto
nav-unlocked-title = Spazio cifrato, aperto
nav-new-in-space = Nuovo elemento in questo spazio
nav-more-actions-space = Altre azioni sullo spazio
nav-trash-title = Apri o chiudi il cestino: qui finiscono gli elementi eliminati

## Viste

types-type-title = Tipo: { $key }
types-group-by-label = Raggruppa { $plural } per
types-by = per { $field }
types-table-of = Tabella di { $plural }
types-no-items = Ancora nessun elemento.
types-group-by-title = Raggruppa per opzione
types-group-by = raggruppa\u2026
types-table-title = Apri come tabella: una colonna per campo, con ordinamento e filtri

## Viste

types-no-spaces = Nessuno spazio.

## Viste

search-type = Scrivi per cercare.
search-none = Nessun risultato per \xAB{ $query }\xBB.
search-docs = { $n ->
        [one] 1 documento
       *[other] { $n } documenti
    }
search-capped = : ce ne sono altri, aggiungi una parola per restringere
search-other-points = { $n ->
        [one] un altro punto
       *[other] altri { $n } punti
    }
search-rest = \u2026 e altri { $n }: cercali nel documento
search-count-title = Paragrafi in cui compare

## Viste

cat-manage-title = Crea, rinomina e sposta le categorie
cat-manage = Gestisci\u2026
cat-no-tags = Nessun tag: si aggiungono nei dettagli di un elemento.

## Viste

cat-no-items = Nessun elemento.

## Accesso

captcha-js = Serve JavaScript per la verifica automatica.

## Pagina iniziale

home-title = spazi
home-folder = Cartella di lavoro:
home-trash-note = ({ $n ->
        [one] 1 elemento
       *[other] { $n } elementi
    }: si ripristinano da l\xEC per 30 giorni)
home-app-only = Su questo server non si scrive nel browser: si scrive con l'<strong>app Scrivistorie</strong> sul tuo computer, e qui i testi si sincronizzano cifrati (il server li conserva senza poterli leggere). Gli spazi che altre persone condividono con te arrivano nell'app.
home-step-1 = <strong>Installa e apri l'app</strong> Scrivistorie sul tuo computer (chiedila a chi ti ha invitato). Aperta, l'app apre da sola il browser all'indirizzo giusto: non serve cercarlo.
home-step-2-before = Nell'app, menu <strong>Scrivistorie \u2192 Sincronizzazione\u2026</strong>: scrivi l'indirizzo di questo server,
home-step-2-after = , e un nome per il computer.
home-step-3 = Si apre questa pagina con un codice: entra con il tuo account e conferma. Da l\xEC l'app sincronizza, e nella <strong>Sincronizzazione\u2026</strong> trovi gli spazi condivisi con te (\xABScarica\xBB).
home-shutdown = Spegni Scrivistorie
home-account = Account
home-lead = Scegli uno spazio o creane uno nuovo.
home-change = Cambia\u2026
home-no-spaces = Non c'\xE8 ancora nessuno spazio.
home-trash = \u{1F5D1} Cestino
space-syncing = Sincronizzazione in corso\u2026
home-sync = Sincronizzazione\u2026
home-sync-note = per ritrovare qui gli spazi di un altro dispositivo
home-new-space-placeholder = Per esempio: Il rifugio
home-account-ready = Il tuo account \xE8 pronto.
menu-account-short = Il mio account
home-shutdown-title = Spegne il server: per riaprire Scrivistorie si rilancia il programma

## Pagina iniziale

setup-title = scegli la cartella
setup-lead = Scegli la cartella in cui lavorare: l\xEC Scrivistorie terr\xE0 i tuoi spazi, un file per ogni elemento. Potrai aggiungere altre cartelle e passare dall'una all'altra dal menu <strong>File</strong>.
setup-no-folder = Nessuna cartella di lavoro aperta. Avvia il server con <code>--data</code> e il percorso di una cartella.

## Pagina iniziale

profile-title = il mio account
loading = Caricamento\u2026

## Accesso

login-title = accesso
login-lead = Entra con il tuo nome utente (o la mail) e la password.
login-user = Nome utente o mail
password = Password
login-submit = Entra
login-register = Non hai un account? Iscriviti
login-ask-invite = Non hai un account? Chiedi un invito a chi gestisce il server.
login-forgot = Password dimenticata?
login-forgot-admin = Password dimenticata? Chiedi un link a un amministratore.
login-link-again = Per collegare un'app si entra ogni volta con la password: cos\xEC l'app non finisce, per sbaglio, sull'account di chi aveva lasciato aperto il browser.

## Accesso

register-title = iscrizione
register-lead = Ti manderemo una mail per confermare l'indirizzo.
register-approval = Dopo la conferma un amministratore approver\xE0 l'account.
password-rules = Almeno { $n } caratteri. Una frase di pi\xF9 parole va benissimo; le password pi\xF9 comuni non si accettano.
register-accept-1 = Ho letto, comprendo e accetto integralmente i
register-terms = Termini e Condizioni d'Uso
register-accept-2 = e la
register-privacy = Privacy Policy
register-required = (obbligatorio)
register-clauses = Ai sensi e per gli effetti degli artt. 1341 e 1342 c.c., approvo specificamente le clausole relative a: { $clauses }.
register-mail-service = Acconsento alla ricezione di comunicazioni tecniche sul servizio
register-mail-commercial = Acconsento alla ricezione di comunicazioni commerciali
register-optional = (facoltativo)
register-have-account = Hai gi\xE0 un account?
register-heading = Iscriviti
register-trap = Sito
email = Mail
username = Nome utente
username-title = Da 2 a 32 caratteri: lettere senza accenti, cifre, punto, trattini
register-name-placeholder = Come ti vedranno gli altri (facoltativo)
password-repeat = Ripeti la password
register-consents = Consensi

## Accesso

forgot-title = password dimenticata
forgot-heading = Password dimenticata
forgot-lead = Scrivi il nome utente o la mail dell'account: ti manderemo un link per sceglierne una nuova.
forgot-submit = Mandami il link
forgot-back = Torna all'accesso

## Accesso

invite-title-reset = nuova password
invite-title = invito
invite-reset-lead-1 = Scegli una password nuova per
invite-reset-lead-2 = Le sessioni aperte si chiuderanno.
invite-lead = Sei stato invitato. Scegli nome utente e password: ti serviranno per entrare.
invite-lead-admin = Sei stato invitato come amministratore. Scegli nome utente e password: ti serviranno per entrare.
invite-save-password = Salva la password
invite-create-account = Crea l'account
invite-invalid = Il link non \xE8 valido o \xE8 scaduto. Chiedine uno nuovo a chi gestisce il server.
invite-go-login = Vai all'accesso
invite-name-placeholder = Come ti vedranno gli altri
invite-email-placeholder = Per entrare e per ritrovare la password

## Accesso

message-resend = Non \xE8 arrivata: rimanda la mail

## Accesso

link-title = collega l'app
link-lead = Scrivi il codice che vedi nell'app Scrivistorie (<em>Sincronizzazione \u2192 Collega un server</em>).
link-not-you = Non sei { $user }, o l'app \xE8 di un'altra persona?
link-heading = Collega l'app
link-code = Codice
link-next = Avanti
link-other-account = Entra con un altro account
link-check-code = Controlla che il codice sia lo stesso che vedi nell'app:
link-note = L'app potr\xE0 sincronizzare i tuoi spazi con questo server (sempre cifrati: il server non li legge). La togli quando vuoi dal profilo, in \xABChiavi API e dispositivi\xBB.
link-refuse = Non collegare
link-accept = Collega
link-profile = Il tuo profilo

## Accesso

legal-back = Torna all'iscrizione

## Accesso

link-confirm-1 = Collegare
link-confirm-2 = al tuo account
legal-unpublished-1 = Il testo non \xE8 ancora stato pubblicato. Chi gestisce il server lo scrive in
legal-unpublished-2 = (Markdown) o ne indica l'indirizzo nel file di configurazione.

## Tipi e campi

schema-type-locked-title = Tipo { $level ->
        [nucleo] del nucleo
       *[other] dello standard
    }: si pu\xF2 estendere con campi tuoi
schema-rel-locked-title = Relazione { $level ->
        [nucleo] del nucleo
       *[other] dello standard
    }
schema-rel-context = di { $type }
schema-type-yours = tipo tuo
schema-level = { $level ->
        [nucleo] nucleo
       *[other] standard
    }
schema-rel-yours = relazione tua
schema-type-uses = { $n ->
        [one] Un elemento usa questo tipo.
       *[other] { $n } elementi usano questo tipo.
    }
schema-type-locked = Tipo { $level ->
        [nucleo] del nucleo
       *[other] dello standard
    }: nome e campi esistenti non si cambiano, ma puoi aggiungere campi tuoi.
schema-field-locked-title = Campo { $level ->
        [nucleo] del nucleo
       *[other] dello standard
    }
schema-items = { $n ->
        [one] 1 elemento
       *[other] { $n } elementi
    }
schema-options-placeholder =
    Protagonista
    Comprimario
    Comparsa
schema-card = ognuno ne collega { $card }
schema-inverse-card = ognuno \xE8 collegato da { $card }
schema-symmetric-same = uguale nei due versi (simmetrica)
schema-all-tree = (tutti quelli dell'albero)
schema-add-type = Aggiungi un tipo
schema-add-from = Aggiungi un tipo di partenza
schema-rel-locked = Relazione { $level ->
        [nucleo] del nucleo
       *[other] dello standard
    }: non si modifica.
schema-version = versione { $v }
schema-none = nessuno
schema-rejected-v = Il file del pacchetto (versione { $v }) \xE8 stato rifiutato:
schema-rejected = Il file del pacchetto \xE8 stato rifiutato:
schema-in-use-v = \xE8 in uso la versione { $v }.
schema-in-use-core = \xE8 in uso solo il nucleo.
schema-fields-incl = (compresi quelli aggiunti ai tipi del nucleo)
schema-upload = Carica un pacchetto\u2026
schema-type-uses-title = Elementi di questo tipo
schema-new-type-button = + Nuovo tipo
schema-tree-rel-title = Relazione dell'albero: i collegamenti sono i figli
schema-tree = albero
schema-new-rel-button = + Nuova relazione
schema-shared = Condiviso
schema-standard = Pacchetto standard
schema-warnings = File dello schema non caricati:
schema-key-title = Chiave nei file degli elementi (non cambia se cambi il nome)
schema-plural = Plurale
schema-has-text = Ha un testo
schema-archived = Archiviato: non si propone per elementi nuovi; quelli esistenti restano.
schema-restore-type = Ripristina il tipo
schema-archive-type-title = Non si propone pi\xF9 per elementi nuovi; quelli esistenti restano
schema-archive-type = Archivia il tipo
schema-fields = Campi
schema-field-name = Nome del campo
schema-title-badge-title = Fa da titolo nell'albero e nei riferimenti
schema-title-badge = titolo
schema-field-uses-title = Elementi che hanno un valore in questo campo
schema-widen-title = Cambia il genere senza perdere i valori
schema-restore = Ripristina
schema-archive-field-title = Nascosto se vuoto; i valori restano nei file
schema-archive = Archivia
schema-option = Opzione
schema-restore-option = Ripristina l'opzione
schema-archive-option = Archivia l'opzione (i valori restano)
schema-new-option = nuova opzione
schema-new-option-label = Nuova opzione
schema-add-field = Aggiungi un campo
schema-field-placeholder = per esempio: Data di nascita
schema-kind = Genere
schema-decimals = Decimali
schema-any = qualsiasi
schema-unit = Unit\xE0
schema-unit-placeholder = per esempio: anni
schema-options = Opzioni, una per riga
schema-help = Aiuto (facoltativo)
schema-help-placeholder = suggerimento mostrato sul campo
schema-add-field-submit = Aggiungi il campo
schema-from = Da
schema-to = A
schema-how = Come
schema-tree-how = relazione dell'albero: i collegamenti sono i figli nell'albero, in ordine
schema-how-many = Quanti
schema-other-side = Dall'altro lato
schema-links = Collegamenti
schema-seen-other-side = Visto dall'altro lato
schema-ordered = In ordine
schema-add-to = Aggiungi un tipo di arrivo
schema-widen-rel-title = Si pu\xF2 allargare, non restringere: i collegamenti esistenti restano validi
schema-widen-rel = Ammetti pi\xF9 collegamenti
schema-widen-inverse-title = Si pu\xF2 allargare, non restringere
schema-widen-inverse = Ammetti pi\xF9 collegamenti dall'altro lato
schema-restore-rel = Ripristina la relazione
schema-archive-rel-title = Non si propone pi\xF9; i collegamenti esistenti restano
schema-archive-rel = Archivia la relazione
schema-rel-hint = I tipi si aggiungono e i limiti si allargano; per restringere si crea una relazione nuova, cos\xEC i collegamenti gi\xE0 scritti restano validi.
schema-attributes = Attributi di ogni collegamento
schema-no-attributes = Nessuno. Un attributo dice qualcosa del collegamento stesso: per esempio il ruolo di un personaggio in una scena.
schema-attr-placeholder = per esempio: Ruolo
schema-add-attr = Aggiungi l'attributo
schema-standard-hint = Tipi, campi e relazioni condivisi da tutti gli utenti, tra il nucleo e i tuoi. Un pacchetto nuovo si accetta solo se aggiunge: la versione cresce, e tipi, campi, opzioni e relazioni di quello in uso restano (si archiviano, non si tolgono), cos\xEC i dati gi\xE0 scritti restano validi.
schema-download = Scarica quello in uso
schema-upload-rejected = Pacchetto rifiutato, niente \xE8 cambiato:
schema-new-rel = Nuova relazione
schema-new-rel-hint = Una relazione tua vale in tutti i tuoi spazi. Il collegamento si scrive nel file dell'elemento di partenza e si vede anche dall'altro lato.
schema-rel-placeholder = per esempio: Madre
schema-inverse-placeholder = per esempio: Figli
schema-symmetric = Uguale nei due versi (per esempio: Coniuge, Amici)
schema-from-any = Da (nessuno: qualsiasi tipo)
schema-to-any = A (nessuno: qualsiasi tipo)
schema-each-links = Ognuno ne collega
schema-each-linked = Ognuno \xE8 collegato da
schema-create-rel = Crea la relazione
schema-new-type = Nuovo tipo
schema-new-type-hint = Un tipo tuo vale in tutti i tuoi spazi. Dopo averlo creato puoi aggiungere i campi.
schema-type-placeholder = per esempio: Fazione
schema-plural-placeholder = per esempio: Fazioni
schema-title-field = Campo del titolo
schema-title-field-title = Il campo che fa da titolo nell'albero e nei riferimenti
schema-create-type = Crea il tipo

## Frontend

you = Tu

## Conflitti di sincronizzazione (cs-core unione.rs, web/src/conflitti.js)
sync-conflict-mark = \u26A0 Conflitto di sincronizzazione: il paragrafo sopra \xE8 la versione di questo computer, quello sotto la versione arrivata da un altro. Tieni quella giusta e cancella l'altra (e questa nota).

## Segnalibri (details.html)
det-bookmarks = Segnalibri
det-no-bookmarks = Nessun segnalibro.
det-no-bookmarks-hint = Nessun segnalibro: seleziona una parola o metti il cursore in un punto, poi \u{1F516} nella barra.
det-bookmark-point = Segnalibro
det-bookmark-edit = Titolo e colore
det-bookmark-remove = Togli il segnalibro
det-bookmark-missing = segnalibro mancante
det-bookmark-link = Collega\u2026
det-bookmark-link-title = Collega il segnalibro
det-bookmark-link-relation = Relazione
det-bookmark-link-target = Documento da collegare
det-bookmark-link-other = Segnalibro nell'altro documento
det-bookmark-link-none = Nessun segnalibro (tutto il documento)

## Controllo ortografico (app.html)
menu-spell = Controllo ortografico
menu-spell-title = Sottolinea le parole sbagliate nella lingua del documento (dizionari di LibreOffice)
menu-dictionaries = Dizionari\u2026
menu-languages = Lingue\u2026
det-shared-with = Condiviso con
det-shared-space = tutto lo spazio
det-shared-doc = questo documento
det-shared-from = da \xAB{ $title }\xBB
det-shared-you = tu
det-shared-offline = Il server non risponde: chi vede tutto lo spazio non si sa adesso.

home-lingue = Lingue
home-lingue-gestisci = Gestisci le lingue\u2026
`;var Le=`# web

## Frontend

w-piccola-terzo-larghezza-testo = Piccola: un terzo della larghezza del testo
w-media-due-terzi-larghezza-testo = Media: due terzi della larghezza del testo
w-piena-tutta-larghezza-testo = Piena: tutta la larghezza del testo
w-immagine = Immagine
w-testo-alternativo = Testo alternativo
w-alt = Alt
w-testo-alternativo-descrive-immagine-chi = Testo alternativo: descrive l'immagine a chi non la vede
w-sostituisci-altro-file = Sostituisci con un altro file\u2026
w-mostra-file-cartella = Mostra il file nella cartella
w-percorso-originale = Percorso originale
w-scarica = Scarica
w-scarica-immagine-questo-indirizzo = Scarica l'immagine da questo indirizzo
w-scegli-file = Scegli il file\u2026
w-carica-file-questa-immagine = Carica il file di questa immagine
w-ai = , con l'AI ({ $via_ai }),
w-questo-blocco-seguono = questo blocco e i { $v0 } che seguono
w-questo-blocco-quello-segue = questo blocco e quello che segue
w-questo-blocco = questo blocco
w-dopo = dopo \xAB{ $etichetta_dove }\xBB
w-piu-avanti-testo = pi\xF9 avanti nel testo
w-all-inizio-testo = all'inizio del testo
w-espressione-trova-anche-testo-vuoto = l'espressione trova anche il testo vuoto
w-espressione-non-valida = espressione non valida: { $v0 }
w-sostituisci = Sostituisci con
w-sostituisci-questo-passa-successivo-invio = Sostituisci questo e passa al successivo (Invio)
w-tutti = Tutti
w-sostituisci-tutti-ctrl-alt-invio = Sostituisci tutti (Ctrl+Alt+Invio)
w-espressione-regolare = Espressione regolare
w-cerca-testo = Cerca il testo
w-testo = { $v0 } di { $length }
w-cifrato-bloccato-aprilo-prima = \u2014 cifrato e bloccato: aprilo prima
w-non-puoi-scriverci = \u2014 non puoi scriverci
w-non-ci-sono-altri-spazi = Non ci sono altri spazi: creane uno dal pannello.
w-sposta = Sposta
w-va-fondo-primo-livello-dello = Va in fondo al primo livello dello spazio scelto, con tutti i suoi figli, i commenti e la cronologia;
w-immagini-usa-copiano-riferimenti-altri = le immagini che usa si copiano. I riferimenti che altri documenti di questo spazio fanno a lui non lo
w-trovano-piu-restano-segnati-come = trovano pi\xF9 (restano, segnati come rotti).
w-sposta-altro-spazio = Sposta in un altro spazio
w-sposta-altro-spazio-2 = Sposta \xAB{ $title }\xBB in un altro spazio
w-spostamento = Spostamento di \xAB{ $title }\xBB\u2026
w-non-spostato = Non spostato: { $message }
w-spostato = \xAB{ $title }\xBB spostato in \xAB{ $v1 }\xBB.
w-pacchetto-contiene-tutto-spazio-non = Il pacchetto contiene tutto lo spazio NON cifrato: chiunque abbia il file pu\xF2 leggerlo. Tienilo al sicuro e cancellalo dopo averlo importato.
w-esporta-chiaro = Esporta in chiaro
w-non-file-json = { $name } non \xE8 un file JSON
w-non-pacchetto-scrivistorie = { $name } non \xE8 un pacchetto Scrivistorie
w-non-importare = Non importare
w-hai-aperto-scrivistorie-pacchetto = Hai aperto con Scrivistorie il pacchetto
w-suoi-elementi-vanno-fondo-allo = {"."} I suoi elementi vanno in fondo allo spazio scelto.
w-importa-nello-spazio = Importa nello spazio
w-non-c-spazio-aperto-cui = Non c'\xE8 uno spazio aperto in cui importarlo: creane uno, poi riapri il file.
w-importa-pacchetto = Importa un pacchetto
w-non-pacchetto-scrivistorie-2 = { $nome } non \xE8 un pacchetto Scrivistorie
w-filtra-righe = Filtra le righe
w-tabella-non-carica = La tabella non si carica: { $message }
w-filtra = Filtra per { $label }
w-tutti-2 = { $label }: tutti
w-colonne = Colonne
w-testo-2 = { $length } di { $length1 }
w-ordina = Ordina per { $label }
w-elemento = Elemento
w-ancora-nessun-elemento-tipo-questo = Ancora nessun elemento di tipo { $v0 } in questo spazio.
w-tua = La tua
w-salvata = Salvata
w-unisci-modifiche = Unisci le modifiche{ $v0 }
w-resto-modifiche-tue-altrui-gia = Il resto delle modifiche (tue e altrui) \xE8 gi\xE0 unito.
w-hai-eliminato-questo-blocco-ma = Hai eliminato questo blocco, ma altrove \xE8 stato modificato.
w-hai-modificato-questo-blocco-ma = Hai modificato questo blocco, ma altrove \xE8 stato eliminato.
w-blocco-cambiato-modo-diverso-entrambe = Il blocco \xE8 cambiato in modo diverso da entrambe le parti.
w-tutte-due = Tutte e due
w-segue-titolo-clic-aprire-doppio = Segue il titolo. Clic per aprire, doppio clic per modificare
w-clic-aprire-doppio-clic-modificare = Clic per aprire, doppio clic per modificare il testo
w-blocco-non-supportato-questa-versione = Blocco \xAB{ $type }\xBB non supportato da questa versione: viene conservato cos\xEC com'\xE8.
w-contenuto-non-supportato-questa-versione = Contenuto non supportato da questa versione
w-trascina-spostare-blocco = Trascina per spostare il blocco
w-scegli-numero-tra-100-100000 = Scegli un numero tra 100 e 100000.
w-caratteri-cartella-spazi-inclusi = Caratteri per cartella, spazi inclusi
w-cartella-editoriale-standard-caratteri-30 = La cartella editoriale standard \xE8 di { $DEFAULT_CARTELLA } caratteri (30 righe da 60 battute).
w-salva = Salva
w-caratteri-cartella = Caratteri per cartella
w-mostra-cartella = Mostra nella cartella
w-esci-scrivistorie = Esci da Scrivistorie
w-esci-scrivistorie-2 = \u23FB Esci da Scrivistorie
w-salva-testo-sospeso-chiude-scrivistorie = Salva il testo in sospeso e chiude Scrivistorie
w-verifica-automatica-corso = Verifica automatica in corso\u2026
w-verifica-automatica-non-riuscita-ricarica = La verifica automatica non \xE8 riuscita: ricarica la pagina.
w-attimo-finisce-verifica-automatica-poi = Un attimo: finisce la verifica automatica, poi il modulo parte da solo\u2026
w-scrivi-cercare-elemento = Scrivi per cercare un elemento\u2026
w-cerca-elemento-collegare = Cerca l\u2019elemento da collegare\u2026
w-data-storia = Data della storia: { $d }
w-trascina-ridimensionare-doppio-clic-larghezza = Trascina per ridimensionare, doppio clic per la larghezza iniziale
w-linea-tempo-quale-calendario-fondamentale = Linea del tempo di quale calendario fondamentale
w-linea-tempo = Linea del tempo di
w-filtra-voci = Filtra le voci
w-mostra-anche-paragrafi-data = Mostra anche i paragrafi con una data
w-paragrafi = Paragrafi
w-linea-tempo-non-carica = La linea del tempo non si carica: { $message }
w-tutto-spazio = { $name } \u2014 tutto lo spazio
w-linea-parallela = Linea parallela di \xAB{ $name }\xBB ({ $span })
w-nello-spazio-non-c-ancora = Nello spazio non c'\xE8 ancora un calendario.
w-crea-elemento-tipo-calendario-mesi = Crea un elemento di tipo Calendario (con i mesi, le ere e, se serve, le ore): in cima allo spazio vale per tutto, dentro un romanzo o un progetto vale per quello. I calendari aggiuntivi si creano dentro il calendario fondamentale. Poi dai una data agli elementi nel campo \xABQuando\xBB, o con \u{1F4C5} nella barra degli strumenti.
w-nuovo-calendario = Nuovo calendario\u2026
w-nessuna-voce-questi-filtri = Nessuna voce con questi filtri.
w-ancora-nessuna-data-questa-linea = Ancora nessuna data su questa linea: dai una data agli elementi nel campo \xABQuando\xBB, o con \u{1F4C5} nella barra degli strumenti (a un paragrafo o all'elemento intero).
w-date-senza-posto-sulla-linea = Date senza posto sulla linea
w-calendari = Calendari
w-non-caricata = \xAB{ $name }\xBB non caricata: { $msg }
w-immagine-non-scaricata = Immagine non scaricata: { $msg }
w-scaricamento-immagini = Scaricamento delle immagini: { $v0 } di { $length }\u2026
w-caricamento-immagini = Caricamento di { $length } immagini\u2026
w-caricamento-immagini-2 = Caricamento delle immagini: { $v0 } di { $length }\u2026
w-cartella-aperta-gestore-file-non = Cartella aperta: il gestore dei file non permette di selezionare il file.
w-cartella-non-aperta = Cartella non aperta: { $message }
w-immagine-incollata-altro-spazio-non = Un'immagine incollata da un altro spazio non \xE8 stata copiata: scegli di nuovo il file.
w-salvataggio-non-riuscito = Salvataggio non riuscito: { $message }
w-modifiche-unite-tue-quelle-fatte = Modifiche unite: le tue e quelle fatte altrove.
w-come-editor-tue-modifiche-testo = Come editor le tue modifiche al testo sono sempre proposte all'autore.
w-prima-invia-scarta-suggerimenti = Prima invia o scarta i suggerimenti.
w-nessuna-modifica-proporre = Nessuna modifica da proporre.
w-suggerimenti-non-inviati = Suggerimenti non inviati: { $message }
w-suggerimento-inviato = Suggerimento inviato.
w-sistema = di sistema
w-nome-categoria-nuova = Nome della categoria nuova
w-dentro = Dentro
w-primo-livello = al primo livello
w-pubblica-tutti = pubblica (per tutti)
w-nuovo-nome = Nuovo nome
w-sposta-dentro-altra-categoria = Sposta dentro un'altra categoria
w-sposta-2 = Sposta su \xAB{ $nome }\xBB
w-giu = Gi\xF9
w-sposta-giu = Sposta gi\xF9 \xAB{ $nome }\xBB
w-rinomina = Rinomina
w-elementi-questa-categoria = Elementi in questa categoria
w-valgono-tutti-spazi-quelle-sistema = Valgono per tutti gli spazi. Quelle di sistema (vengono con Scrivistorie) e quelle pubbliche le vedono tutti e le gestisce un amministratore. Le tue personali le vedi tu e chi accede ai tuoi spazi, come editor, commentatore o lettore; le cambi solo tu. Un elemento si mette in una categoria dai suoi dettagli.

## Frontend

sugg-action-modifica = modificare
sugg-action-eliminazione = eliminare
sugg-action-inserimento = aggiungere
sugg-action-spostamento = spostare
sugg-action-campo = cambiare un campo
sugg-action-oggetto = creare un elemento
sugg-head-you = \u270E Hai proposto{ $via } di { $action }:
sugg-head = \u270E { $who }{ $via } propone di { $action }:
sugg-someone = Qualcuno
sugg-move-here = \u21B3 qui andrebbe \xAB{ $label }\xBB
sugg-moved-block = il blocco spostato
merge-intro = Alcuni blocchi sono stati cambiati sia da te sia altrove. { $n ->
        [one] C'\xE8 una scelta da fare
       *[other] Ci sono { $n } scelte da fare
    }: per ogni punto scegli quale versione tenere, o tutte e due.
img-downloading = { $n ->
        [one] Scaricamento di un'immagine\u2026
       *[other] Scaricamento di { $n } immagini\u2026
    }
img-download-failed = { $ok ->
        [0] {""}
       *[other] Scaricate { $ok }; {""}
    }non scaricate { $n }: { $list }
img-downloaded = { $n ->
        [one] Immagine scaricata.
       *[other] Scaricate { $n } immagini.
    }
cat-delete-confirm = Eliminare la categoria \xAB{ $nome }\xBB{ $n ->
        [0] {""}
        [one] {" "}e quella dentro
       *[other] {" "}e le { $n } dentro
    }? Gli elementi restano, solo senza questa categoria.
ref-edit = Modifica il riferimento
ref-linked-to = Collegato a
ref-follow-title = Segui il titolo dell'elemento
ref-unlink-title = Il testo resta, il collegamento no
ref-unlink = Togli il collegamento
ref-apply = Applica

## Frontend (main.js)

w-modifiche-salvare = modifiche da salvare
w-suggerimenti-inviare = suggerimenti da inviare
w-modificato-altrove = modificato altrove
w-app-non-risponde = L'app non risponde.
w-app-non-collegata-server-collegala = L'app non \xE8 collegata a un server: collegala da \xABSincronizzazione\u2026\xBB.
w-server-raggiungibile-sincronizzazione-corso = Server { $server } raggiungibile: sincronizzazione in corso.
w-server-non-risponde-riprovo-solo = Il server { $server } non risponde. Riprovo da solo ogni { $v1 } minuti.
w-sessione-non-piu-valida-apri = La sessione non \xE8 pi\xF9 valida: apri di nuovo l'indirizzo con ?token=\u2026 che il server stampa all'avvio, poi ricarica.
w-sessione-non-piu-valida-riapri = Sessione non pi\xF9 valida: riapri l'indirizzo con il token stampato dal server.
w-server-non-risponde-ancora-esecuzione = Il server non risponde: \xE8 ancora in esecuzione?
w-chiudi-pannello = Chiudi il pannello
w-dialogo-ai = Dialogo con l'AI \u2014 { $spaceName }
w-dialogo = Dialogo
w-grafo-relazioni = Grafo delle relazioni \u2014 { $spaceName }
w-grafo = Grafo \xB7 { $v0 }
w-grafo-spazio = Grafo \xB7 spazio
w-ai-chiama-questo-blocco = L'AI chiama questo blocco { $label }
w-blocco-paragrafo-titolo-cambio-scena = Un blocco \xE8 un paragrafo, un titolo, un cambio di scena o un elenco intero
w-questo-elemento-non-ha-testo = Questo elemento non ha un testo. Campi e relazioni sono nella colonna dei dettagli.
w-questo-testo-stato-modificato-altrove = Questo testo \xE8 stato modificato altrove mentre scrivevi: le tue ultime modifiche non sono ancora salvate.
w-questo-testo-stato-modificato-altrove-2 = Questo testo \xE8 stato modificato altrove mentre scrivevi.
w-unisci-modifiche-2 = Unisci le modifiche\u2026
w-tuo-testo-stato-copiato-negli = Il tuo testo \xE8 stato copiato negli appunti.
w-copia-mio-testo = Copia il mio testo
w-scarta-mie-carica-versione-salvata = Scarta le mie e carica la versione salvata
w-sei-editor-modifiche-fai-testo = Sei editor: le modifiche che fai al testo diventano proposte per l'autore, che le accetta o le rifiuta.
w-modalita-revisione-modifiche-testo-spostamenti = Modalit\xE0 revisione: le modifiche al testo, gli spostamenti e i campi nei dettagli diventano suggerimenti, da accettare o rifiutare.
w-invia-suggerimenti = Invia i suggerimenti
w-scarta = Scarta
w-esci-dalla-modalita-revisione = Esci dalla modalit\xE0 revisione
w-questo-elemento-stato-spostato-cestino = Questo elemento \xE8 stato spostato nel cestino o eliminato.
w-errore-caricamento = Errore nel caricamento.
w-riprova = Riprova
w-questo-elemento-cestino-modificarlo-ripristinalo = Questo elemento \xE8 nel cestino: per modificarlo, ripristinalo dal menu \u22EE nella colonna sinistra.
w-sola-lettura-qui-sei-commentatore = Sola lettura: qui sei commentatore. Seleziona il testo e premi \u{1F4AC} per commentare, o \u270E per proporre modifiche.
w-sola-lettura-qui-sei-lettore = Sola lettura: qui sei lettore.
w-spazio-cifrato-bloccato-sue-schede = Uno spazio cifrato si \xE8 bloccato: le sue schede sono chiuse.
w-ai-non-disponibile = L'AI non \xE8 disponibile.
w-prima-configura-servizio-ai-impostazioni = Prima configura un servizio: AI \u2192 Impostazioni dell'AI.
w-autori-vedono-nei-documenti-puoi = Gli autori si vedono nei documenti che puoi modificare.
w-dialogo-questa-proposta-non-c = Il dialogo di questa proposta non c'\xE8 pi\xF9.
w-elemento-nuovo = per l'elemento nuovo
w-sul-blocco-comincia = sul blocco che comincia con \xAB{ $inizio }{ $v1 }\xBB
w-rifai-proposta-partendo-dal-testo = Rifai la proposta { $dove } in \xAB{ $title }\xBB, partendo dal testo attuale:
w-suggerimento-accettato-unito-testo-attuale = Suggerimento accettato e unito al testo attuale.
w-blocco-suggerimento-non-c-piu = Il blocco del suggerimento non c'\xE8 pi\xF9: puoi solo rifiutarlo.
w-eliminare-blocco = Eliminare il blocco?
w-blocco-cambiato-dopo-proposta-eliminarlo = Il blocco \xE8 cambiato dopo la proposta di eliminarlo. Eliminarlo comunque?
w-elimina-comunque = Elimina comunque
w-suggerimento = suggerimento di { $autore_nome }
w-suggerimento-2 = Il suggerimento
w-testo-attuale = Il testo attuale
w-trascina-ridimensionare = Trascina per ridimensionare
w-questo-riferimento-punta-qualcosa-non = Questo riferimento punta a qualcosa che non esiste pi\xF9.
w-div-class-empty-state-nessun = Nessun documento attivo.
w-div-class-empty-state-dialogo = Dialogo con l'AI. Il testo che legge \xE8 quello indicato sopra il campo del messaggio: \xAB\uFF0B Testo aperto\xBB aggiunge quello dell'ultimo pannello usato.
w-div-class-empty-state-tabella = Tabella: scegli una riga per vederne qui i dettagli; doppio clic per aprire l'elemento.
w-div-class-empty-state-linea = Linea del tempo: scegli una voce per vederne qui i dettagli; doppio clic per aprire il testo.
w-div-class-empty-state-grafo = Grafo delle relazioni: scegli un elemento per vederne qui i dettagli; doppio clic per aprirlo.
w-creazione-non-riuscita = Creazione non riuscita: { $message }
w-spazio-cifrato-bloccato-aprilo-prima = Lo spazio \xE8 cifrato e bloccato: aprilo prima.
w-non-caricata-2 = \xAB{ $name }\xBB non caricata: { $v1 }
w-scegli-scrivi-tipo = Scegli o scrivi un tipo.
w-qui-non-c-ancora-calendario = Qui non c'\xE8 ancora un calendario: creane uno (Nuovo \u2192 Calendario) nello spazio o nel progetto.
w-calendario = Calendario
w-data = Data di
w-questo-paragrafo = questo paragrafo
w-tutto = tutto { $title }
w-togli-data = Togli la data
w-data-storia-2 = Data della storia
w-calendario-2 = Calendario
w-data-2 = Data
w-nome-mese-se-c-dell = Con il nome del mese e, se c'\xE8, dell'era; l'ora in fondo (\xABore 18\xBB). Compare nella linea del tempo.
w-apri-prima-documento = Apri prima un documento.
w-seleziona-prima-pezzo-testo = Seleziona prima un pezzo di testo.
w-nessun-elemento-trovato = Nessun elemento trovato
w-scegli-dall-elenco-elemento-collegare = Scegli dall'elenco l'elemento da collegare.
w-tipi-non-disponibili = Tipi non disponibili: { $message }
w-modelli-non-disponibili = Modelli non disponibili: { $message }
w-composizione-pdf = Composizione dei PDF\u2026
w-composizione-pdf-2 = Composizione del PDF\u2026
w-esportazione = Esportazione\u2026
w-esportato = Esportato
w-scegli-prima-elemento-tutto-spazio = Scegli prima un elemento; per tutto lo spazio c'\xE8 \xABGrafo dello spazio\xBB.
w-apri-prima-spazio = Apri prima uno spazio.
w-apri-prima-documento-2 = Apri prima il documento.
w-scrivistorie-non-spento = Scrivistorie non spento: { $message }
w-spazi-cifrati-bloccati = Spazi cifrati bloccati.

## Frontend (main.js)

block-pos = Blocco { $n } di { $total }
block-pos-ai = Blocco { $n } di { $total } \xB7 per l'AI { $label }
review-pending = Modalit\xE0 revisione: { $n ->
        [one] 1 modifica da proporre
       *[other] { $n } modifiche da proporre
    }.
import-unconverted = ; { $count } { $n ->
        [one] valore non convertito resta
       *[other] valori non convertiti restano
    } come testo, da correggere

## Frontend (main.js)

import-images = , { $count } { $n ->
        [one] immagine
       *[other] immagini
    }
import-missing = {" "}({ $count } { $n ->
        [one] mancante
       *[other] mancanti
    })
import-done = Importati { $count } elementi{ $extra }.

## Frontend (menu e dialoghi)

w-appunti-non-sono-disponibili = gli appunti non sono disponibili
w-copia-percorso-cartella = Copia il percorso della cartella
w-copia-percorso-file = Copia il percorso del file
w-condividi = Condividi\u2026
w-persone = Persone\u2026
w-esporta-spazio-non-cifrato = Esporta lo spazio (non cifrato)\u2026
w-ai-questo-spazio = L'AI in questo spazio\u2026
w-elimina-spazio = Elimina spazio\u2026
w-elimina-definitivamente = Elimina definitivamente\u2026
w-salva-versione = Salva una versione\u2026
w-sposta-altro-spazio-3 = Sposta in un altro spazio\u2026
w-sposta-cestino = Sposta nel cestino
w-percorso-non-copiato = Percorso non copiato: { $message }
w-nuovo-titolo = Nuovo titolo
w-ai-puo-lavorare-questo-spazio = L'AI pu\xF2 lavorare in questo spazio.
w-ai-non-lavora-piu-questo = L'AI non lavora pi\xF9 in questo spazio.
w-blocca-spazio = Blocca lo spazio
w-password-dello-spazio = Password dello spazio\u2026
w-togli-cifratura = Togli la cifratura\u2026
w-apri-spazio = Apri lo spazio\u2026
w-cifra-spazio = Cifra lo spazio\u2026
w-nuovo-nome-dello-spazio = Nuovo nome dello spazio
w-eliminare-spazio-tutto-suo-contenuto = Eliminare lo spazio \xAB{ $name }\xBB? Tutto il suo contenuto va nel cestino, da cui si pu\xF2 ripristinare per 30 giorni: ripristinando un elemento, lo spazio torna.
w-elimina-spazio-2 = Elimina spazio
w-eliminazione-dello-spazio-contenuto-va = Eliminazione dello spazio \xAB{ $name }\xBB: il contenuto va nel cestino\u2026
w-spazio-non-eliminato = Spazio non eliminato: { $message }
w-non-rinominato = Non rinominato: { $message }
w-spostamento-cestino = Spostamento di \xAB{ $title }\xBB nel cestino\u2026
w-spostato-cestino-puo-ripristinare-30 = \xAB{ $title }\xBB{ $more } spostato nel cestino. Si pu\xF2 ripristinare per 30 giorni.
w-non-spostato-cestino = Non spostato nel cestino: { $message }
w-ripristino = Ripristino di \xAB{ $title }\xBB\u2026
w-ripristinato = \xAB{ $title }\xBB ripristinato in \xAB{ $where }\xBB.
w-ripristinato-spazio-cui-veniva-tornato = \xAB{ $title }\xBB ripristinato: lo spazio da cui veniva \xE8 tornato.
w-non-ripristinato = Non ripristinato: { $message }
w-eliminare-sempre-tutto-quello-contiene = Eliminare per sempre \xAB{ $title }\xBB e tutto quello che contiene? Non si potr\xE0 pi\xF9 recuperare.
w-elimina-sempre = Elimina per sempre
w-eliminazione = Eliminazione di \xAB{ $title }\xBB\u2026
w-non-eliminato = Non eliminato: { $message }
w-eliminare-sempre-elementi-cestino-vengono = Eliminare per sempre gli elementi del cestino che vengono da \xAB{ $label }\xBB?
w-svuotare-cestino-tutti-elementi-suo = Svuotare il cestino? Tutti gli elementi al suo interno verranno eliminati per sempre.
w-svuotamento-cestino = Svuotamento del cestino\u2026
w-cestino-non-svuotato = Cestino non svuotato: { $message }
w-forze = Forze
w-cerchi-concentrici = Cerchi concentrici
w-cerchio = Cerchio
w-nessun-collegamento-mostrare-questi-filtri = Nessun collegamento da mostrare con questi filtri.
w-disposizione = Disposizione
w-trova-elemento = Trova un elemento
w-mostra-anche-collegamenti-dell-albero = Mostra anche i collegamenti dell'albero (libro \u2192 capitoli\u2026)
w-senza-collegamenti = Senza collegamenti
w-mostra-anche-elementi-non-hanno = Mostra anche gli elementi che non hanno collegamenti
w-mostra-tutto-grafo = Mostra tutto il grafo
w-adatta = Adatta
w-questo-elemento-non-c-piu = Questo elemento non c'\xE8 pi\xF9: scegli un altro elemento, o il grafo dello spazio dal menu \u22EE dello spazio.
w-torna-grafo-prima = Torna al grafo di prima
w-indietro = Indietro
w-tutto-spazio-2 = Tutto lo spazio
w-gruppo = Gruppo di
w-clic-dettagli-doppio-clic-apri = Clic: dettagli \xB7 doppio clic: apri \xB7 clic destro: passa al gruppo di quell'elemento
w-mostra-questo-tipo = Mostra questo tipo
w-nascondi-questo-tipo = Nascondi questo tipo
w-caricamento-non-riuscito = Caricamento non riuscito: { $message }
w-crea-elemento-importa-tutto-dentro = Crea un elemento \xAB{ $title }\xBB e importa tutto dentro di lui
w-si-no = s\xEC/no
w-cosa-diventa = Che cosa diventa { $name }
w-campo-libero-com = campo libero, com'\xE8
w-non-importare-2 = non importare
w-scrivi-nome-nuovo-spazio = Scrivi il nome del nuovo spazio.
w-importazione-non-riuscita = Importazione non riuscita: { $message }
w-non-esiste-ancora-verra-creata = non esiste ancora: verr\xE0 creata
w-cartella-scrivistorie = cartella di Scrivistorie
w-non-cartella = non \xE8 una cartella
w-usa-comunque = Usa comunque
w-usa-questa-cartella = Usa questa cartella
w-percorso-cartella = Percorso della cartella
w-cartella-superiore = Cartella superiore
w-sottocartelle = Sottocartelle
w-nome-cartella-nuova = nome della cartella nuova
w-nome-cartella-nuova-2 = Nome della cartella nuova
w-sfoglia-sistema = Sfoglia con il sistema\u2026
w-oppure-crea-dentro = oppure crea dentro:
w-questa-cartella = Questa cartella: { $v0 }.
w-nessuna-sottocartella = Nessuna sottocartella.
w-cartella-non-esiste-ancora-verra = La cartella non esiste ancora: verr\xE0 creata.
w-usa-cartella = Usa la cartella \xAB{ $name }\xBB
w-se-non-esiste-viene-creata = { $suggested } \u2014 se non esiste viene creata
w-scegli-altra-cartella = Scegli un'altra cartella
w-cartelle-non-disponibili = Cartelle non disponibili: { $message }
w-apri = Apri
w-toglie-cartella-questo-elenco-file = Toglie la cartella da questo elenco: i file restano dove sono
w-non-trovata = non trovata
w-cartelle-lavoro = Cartelle di lavoro
w-ogni-cartella-ha-suoi-spazi = Ogni cartella ha i suoi spazi. Qui passi da una cartella all'altra, o ne aggiungi una nuova.
w-server-stato-avviato-data-cambiare = Il server \xE8 stato avviato con --data: per cambiare cartella, avvialo senza.
w-aggiungi-altra-cartella = Aggiungi un'altra cartella\u2026
w-apri-questa-cartella = Apri questa cartella
w-spegnere-scrivistorie-testo-sospeso-viene = Spegnere Scrivistorie? Il testo in sospeso viene salvato prima. Per riaprirlo, lancia di nuovo il programma.
w-spegni = Spegni
w-scrivistorie-spento-puoi-chiudere-questa = Scrivistorie \xE8 spento. Puoi chiudere questa scheda.
w-riaprirlo-lancia-nuovo-programma-riapre = Per riaprirlo, lancia di nuovo il programma: si riapre sull'ultima cartella di lavoro.

## Importazione

imp-items = { $n ->
        [one] 1 elemento
       *[other] { $count } elementi
    }
imp-words = { $n ->
        [one] 1 parola
       *[other] { $count } parole
    }
imp-files = { $n ->
        [one] 1 file
       *[other] { $count } file
    }
imp-folders = { $n ->
        [one] 1 cartella
       *[other] { $count } cartelle
    }
imp-images = { $n ->
        [one] 1 immagine
       *[other] { $count } immagini
    }
imp-links = { $n ->
        [one] 1 collegamento
       *[other] { $count } collegamenti
    }
imp-links-unresolved = { $n ->
        [one] 1 collegamento [[\u2026]]
       *[other] { $count } collegamenti [[\u2026]]
    }
imp-found = { $n ->
        [one] 1 trovata
       *[other] { $count } trovate
    }
imp-missing-files = { $n ->
        [one] 1 file mancante
       *[other] { $count } file mancanti
    }
imp-web-addresses = { $n ->
        [one] 1 indirizzo web
       *[other] { $count } indirizzi web
    }
imp-tables = { $n ->
        [one] 1 tabella importata
       *[other] { $count } tabelle importate
    }
imp-code-blocks = { $n ->
        [one] 1 blocco di codice
       *[other] { $count } blocchi di codice
    }
imp-fences = { $n ->
        [one] 1 riga "\`\`\`" spaiata o di un blocco vuoto tolta
       *[other] { $count } righe "\`\`\`" spaiate o di blocchi vuoti tolte
    }
imp-indented = { $n ->
        [one] 1 gruppo di righe rientrate trattato
       *[other] { $count } gruppi di righe rientrate trattati
    }
imp-html = { $n ->
        [one] 1 blocco HTML ridotto
       *[other] { $count } blocchi HTML ridotti
    }
imp-skipped = { $n ->
        [one] 1 file ignorato
       *[other] { $count } file ignorati
    }
imp-reading = Lettura di { $files } Markdown\u2026
imp-uploading = Caricamento: { $done } di { $files } Markdown\u2026
imp-analysing = Analisi di { $files }: conversione dei testi e della struttura\u2026
imp-uploading-images = Caricamento delle immagini: { $done } di { $images }\u2026
imp-from = Da
imp-summary = : { $files } e { $folders }, { $items } da creare.
imp-r-links = { $what } tra file diventati riferimenti
imp-r-links-unresolved = { $what } senza destinazione, rimasti testo
imp-r-found = { $what } e da copiare nello spazio
imp-r-missing = { $what } nella cartella scelta (resteranno segnaposto da sostituire)
imp-r-remote = { $what } (segnaposto: si scaricano dal pannello dei dettagli di ogni testo, con \xABScarica le immagini esterne\xBB)
imp-r-code = { $what } in paragrafi con il formato codice
imp-r-fences = { $what }: il testo dopo non diventa codice
imp-r-indented = { $what } come testo, non come codice
imp-r-html = { $what } al testo
imp-r-skipped = { $what } (non Markdown)
imp-importing = Importazione di { $items }\u2026

## Frontend (modelli, cronologia, git)

w-modello-nuovo = Modello nuovo
w-modello-nuovo-parte-come-copia = Il modello nuovo parte come copia di quello aperto.
w-modelli = Modelli
w-sorgente-typst-modello = Sorgente Typst del modello
w-documento-d-esempio = il documento d'esempio
w-documento-attivo = il documento attivo
w-anteprima = Anteprima
w-duplica = Duplica\u2026
w-caratteri = Caratteri\u2026
w-vai-riga = Vai alla riga { $n }
w-modifiche-non-salvate = Modifiche non salvate.
w-fornito-app = fornito con l'app
w-fornito-app-modificato = Fornito con l'app, modificato
w-fornito-app-2 = Fornito con l'app
w-modifiche-modello-non-sono-salvate = Le modifiche al modello non sono salvate. Lasciarle?
w-lascia-modifiche = Lascia le modifiche
w-composizione = Composizione\u2026
w-prime-pagine = Le prime { $length } pagine di { $total }.
w-dai-nome-modello = Dai un nome al modello.
w-salvato-ma-non-compone-correggi = Salvato, ma non si compone: correggi gli errori prima di esportare.
w-salvato = Salvato.
w-mio-modello = Il mio modello
w-togliere-dalla-cartella-caratteri-modelli = Togliere \xAB{ $name }\xBB dalla cartella dei caratteri? I modelli che lo usano ripiegheranno su un altro carattere.
w-nessun-carattere-aggiunto-modelli-usano = Nessun carattere aggiunto: i modelli usano quelli incorporati e quelli del sistema.
w-caratteri-modelli = Caratteri dei modelli
w-modelli-possono-usare-caratteri-incorporati = I modelli possono usare i caratteri incorporati (Libertinus Serif, New Computer Modern, DejaVu Sans Mono), quelli installati sul computer e quelli aggiunti qui (TTF, OTF), che restano nella cartella dei modelli. In un modello:
w-aggiunti = Aggiunti
w-aggiungi-carattere = Aggiungi un carattere\u2026
w-tutte-famiglie-disponibili = Tutte le famiglie disponibili
w-rimettere-com-era-quando-arrivato = Rimettere \xAB{ $name }\xBB com'era quando \xE8 arrivato con l'app? Le modifiche si perdono (per tenerle, prima \xABDuplica\u2026\xBB).
w-ripristinato-2 = Ripristinato.
w-eliminare-modello-file-cancella-dalla = Eliminare il modello \xAB{ $name }\xBB? Il file si cancella dalla cartella dei modelli.
w-modelli-impaginazione = Modelli di impaginazione
w-modelli-decidono-aspetto-pdf-pagina = I modelli decidono l'aspetto del PDF: pagina, caratteri, frontespizio, titoli, cambio di scena. Sono file Typst: un modello definisce
w-guida-typst = Guida di Typst
w-descrizione = Descrizione
w-anteprima-2 = Anteprima con
w-testo-3 = in \xAB{ $sezione }\xBB
w-esportato-qualche-avviso = Esportato, con qualche avviso
w-stampa-conviene-ogni-immagine-arrivi = Per la stampa conviene che ogni immagine arrivi ad almeno 300 dpi alla misura scelta: con \xABDimensione\xBB nell'editor (un terzo, due terzi, tutta la larghezza) la si rimpicciolisce, oppure la si sostituisce con un file pi\xF9 grande.
w-ho-capito = Ho capito
w-perm-esporta = pu\xF2 esportare, copiare e duplicare
w-perm-esporta-nota = Senza \xABpu\xF2 esportare, copiare e duplicare\xBB l'app di chi riceve non esporta, non copia n\xE9 duplica, non porta in altri spazi e non passa all'AI, e tiene la copia cifrata sul disco (resta chi fotografa lo schermo o ricopia a mano).
w-copia-non-permessa = Chi te l'ha condiviso non permette di copiare questo testo.
w-accesso-tolto-titolo = Accesso tolto
w-accesso-tolto-da = { $owner } ti ha tolto l'accesso a \xAB{ $name }\xBB.
w-accesso-tolto = Ti \xE8 stato tolto l'accesso a \xAB{ $name }\xBB.
w-accesso-tolto-copia-eliminata = La copia su questo computer \xE8 stata eliminata.
w-accesso-tolto-copia-resta = La copia su questo computer resta, ma non si sincronizza pi\xF9.
w-testo-iniziale = Testo iniziale
w-modifiche = Modifiche
w-modifiche-giorno = Modifiche del giorno
w-versione = Versione
w-prima-ripristino = Prima di un ripristino
w-modifica-esterna = Modifica esterna
w-1-blocco-uguale = \u2026 1 blocco uguale \u2026
w-nessuna-differenza-testo-attuale = Nessuna differenza con il testo attuale.
w-esempio-prima-stesura = Per esempio: Prima stesura
w-nota-facoltativa = Nota (facoltativa)
w-nome-versione = Nome della versione
w-nota = Nota
w-salva-versione-2 = Salva la versione
w-versione-salvata-trovi-cronologia-versioni = Versione \xAB{ $name }\xBB salvata. La trovi in Cronologia e versioni.
w-salva-versione-3 = Salva una versione di \xAB{ $title }\xBB
w-testo-adesso-resta-conservato-questo = Il testo di adesso resta conservato con questo nome; continui a scrivere sullo stesso documento.
w-scegli-versione-sinistra-confrontarla-testo = Scegli una versione a sinistra per confrontarla con il testo attuale.
w-testo-attuale-2 = Testo attuale
w-nasce-revisione-quando-cambiano-almeno = Nasce una revisione quando cambiano almeno { $threshold } parole, e una al giorno.
w-versioni-salvate = Versioni salvate
w-ancora-nessuna-versione-revisioni-nascono = Ancora nessuna versione: le revisioni nascono con modifiche sostanziali, una volta al giorno, o con \xABSalva una versione\xBB.
w-testo-4 = da { $da }
w-firmata = firmata da { $nome } \u2713
w-firma-non-verificata = \u26A0 firma non verificata
w-carico = Carico\u2026
w-confronta-testo-attuale = Confronta con il testo attuale
w-leggi-questa-versione = Leggi questa versione
w-ripristina-questo-testo = Ripristina questo testo\u2026
w-rinomina-2 = Rinomina\u2026
w-elimina-versione = Elimina la versione\u2026
w-testo-attuale-sara-sostituito-questo = Il testo attuale sar\xE0 sostituito da questo. Resta nella cronologia (\xABPrima di un ripristino\xBB), cos\xEC puoi tornare indietro. Campi e collegamenti non cambiano.
w-testo-ripristinato-testo-prima-cronologia = Testo ripristinato. Il testo di prima \xE8 nella cronologia.
w-testo-ripristinato = Testo ripristinato.
w-versione-sparisce-dalla-cronologia-testo = La versione \xAB{ $name }\xBB sparisce dalla cronologia; il testo attuale non cambia.
w-versione-eliminata = Versione eliminata.
w-cronologia = Cronologia di \xAB{ $title }\xBB
w-controllo-git = Controllo di git\u2026
w-home-anna-documenti-archivio-storie = /home/anna/Documenti/archivio-storie
w-https-github-com-anna-storie = https://github.com/anna/storie.git (facoltativo)
w-tuo-nome-utente-sul-servizio = il tuo nome utente sul servizio
w-token-accesso-personale = token di accesso personale
w-accesso-remoto-utente-token = Accesso al remoto (utente e token)
w-indirizzo-https-chiede-accesso-posto = Per un indirizzo https:// che chiede l'accesso. Al posto della password serve un token di accesso personale con il permesso di scrittura: su GitLab \xABPreferences \u2192 Access tokens\xBB con \xABwrite_repository\xBB, su GitHub \xABSettings \u2192 Developer settings \u2192 Personal access tokens\xBB con \xABContents: read and write\xBB. Per un indirizzo git@\u2026 vale la chiave SSH del computer (senza frase, o con ssh-agent).
w-token = Token
w-ricorda-token-questo-computer-cartella = Ricorda il token su questo computer (nella cartella dei dati, leggibile solo da te)
w-cartella-https-git = una cartella, o https://\u2026 / git@\u2026
w-spazi-ci-sono-gia-questo = Gli spazi che ci sono gi\xE0 su questo computer si sostituiscono con quelli dell'archivio: le modifiche fatte qui dopo l'esportazione si perdono. Per lavorare su pi\xF9 computer insieme c'\xE8 la sincronizzazione.
w-salvato-lascialo-vuoto-usarlo = salvato: lascialo vuoto per usarlo
w-niente-nuovo-registrare-archivio-era = Niente di nuovo da registrare: l'archivio era gi\xE0 aggiornato.
w-uniti-commit-remoto-aveva-piu = Uniti i commit che il remoto aveva in pi\xF9.
w-inviato-remoto = Inviato al remoto.
w-lettura = Lettura\u2026
w-spazio-cifrato = Spazio cifrato
w-c-gia-sostituisce = c'\xE8 gi\xE0{ $v0 }: si sostituisce
w-scegli-almeno-spazio = Scegli almeno uno spazio.
w-sostituisci-importa = Sostituisci e importa
w-importazione = Importazione\u2026
w-file-tipi-campi = { $tipi } file di tipi e campi
w-portachiavi-apre-sua-password = il portachiavi (si apre con la sua password)
w-archivio-importato = Archivio importato.
w-archivio-git = Archivio git
w-tutti-spazi-repository-git-testi = Tutti gli spazi in un repository git: i testi in Markdown da leggere ovunque, la cronologia nei commit (con chi ha scritto e quando), e nella cartella _scrivistorie gli spazi come li salva l'app (con cronologia, commenti e immagini) per riaprirli su un altro computer. Gli spazi cifrati restano cifrati. Serve git installato sul computer; per il remoto, utente e token qui sotto (o le credenziali gi\xE0 configurate in git).
w-cartella-repository = Cartella del repository
w-repository-remoto = Repository remoto
w-invia-remoto-dopo-esportazione = Invia al remoto dopo l'esportazione
w-git-non-installato-scaricalo-git = git non \xE8 installato: scaricalo da git-scm.com, poi riapri questo dialogo.

## Frontend (modelli, cronologia, git)

git-replace-confirm = { $n ->
        [one] Uno spazio c'\xE8 gi\xE0
       *[other] { $n } spazi ci sono gi\xE0
    } su questo computer: importandoli si sostituiscono con la versione dell'archivio. Continuare?

## Frontend (cifratura e sincronizzazione)

w-fatto = Fatto
w-tua-chiave-recupero = La tua chiave di recupero
w-se-dimentichi-password-portachiavi-solo = Se dimentichi la password del portachiavi, solo questa chiave apre i tuoi spazi cifrati. Nessuno, nemmeno noi, pu\xF2 recuperarli senza.
w-copiata = Copiata
w-copia = Copia
w-stampa = Stampa\u2026
w-stampala-scrivila-carta-tienila-lontano = Stampala o scrivila su carta e tienila lontano dal computer. Si mostra una volta sola.
w-ho-messa-sicuro = L'ho messa al sicuro
w-portachiavi-spazi-cifrati = Un portachiavi per gli spazi cifrati
w-password-portachiavi-almeno-caratteri-frase = Password del portachiavi (almeno { $min_password } caratteri: una frase va benissimo)
w-crea-portachiavi = Crea il portachiavi
w-spazi-cifrati-aprono-portachiavi-protetto = Gli spazi cifrati si aprono con il portachiavi, protetto da una password. La password serve una volta per sessione; dopo 10 minuti senza usare uno spazio cifrato, si blocca da solo.
w-password-non-puo-recuperare-dopo = La password non si pu\xF2 recuperare: dopo ti daremo una chiave di recupero da stampare.
w-portachiavi-dell-account = Il portachiavi dell'account
w-password-quella-scelta-quando-creato = su { $server }: la password \xE8 quella scelta quando lo si \xE8 creato (anche su un altro computer).
w-portachiavi-questa-app-non-collegata = Il portachiavi di questa app (non collegata a un server): la password \xE8 quella scelta quando lo si \xE8 creato.
w-apri-portachiavi = Apri il portachiavi
w-password-portachiavi = Password del portachiavi
w-password-dimenticata-usa-chiave-recupero = Password dimenticata? Usa la chiave di recupero.
w-chiave-recupero = Chiave di recupero
w-chiave-recupero-13-gruppi-4 = La chiave di recupero (13 gruppi di 4 caratteri)
w-password-nuova-portachiavi = Password nuova del portachiavi
w-ripeti-password-nuova = Ripeti la password nuova
w-apri-cambia-password = Apri e cambia la password
w-apri-spazio-sua-password = Apri lo spazio con la sua password
w-password-dello-spazio-2 = Password dello spazio
w-questo-spazio-non-tuo-portachiavi = Questo spazio non \xE8 nel tuo portachiavi: forse viene da un altro computer.
w-aperto-sua-password-entra-tuo = Aperto con la sua password, entra nel tuo portachiavi: le prossime volte baster\xE0 quello.
w-cifra-spazio-2 = Cifra lo spazio
w-serve-portachiavi-aperto = Serve il portachiavi aperto.
w-documenti-cronologia-immagini-nome-dello = Documenti, cronologia, immagini, nome dello spazio e quello che ha nel cestino vengono riscritti cifrati. Da qui in poi lo spazio si apre con il portachiavi.
w-copie-chiaro-esistono-gia-altrove = Le copie in chiaro che esistono gi\xE0 altrove restano: backup, cestino del sistema, versioni vecchie su un disco di rete. Se contano, cancellale tu.
w-negli-spazi-cifrati-ai-ora = Negli spazi cifrati l'AI per ora non lavora.
w-togli-cifratura-2 = Togli la cifratura a \xAB{ $name }\xBB
w-riscrivi-chiaro = Riscrivi in chiaro
w-tutto-spazio-viene-riscritto-chiaro = Tutto lo spazio viene riscritto in chiaro sul disco: chiunque abbia accesso al computer potr\xE0 leggerlo.
w-password = Password di \xAB{ $name }\xBB
w-password-dello-spazio-lasciala-vuota = Password dello spazio (lasciala vuota per toglierla)
w-piu-portachiavi-aprire-questo-spazio = In pi\xF9 al portachiavi: per aprire questo spazio su un computer che non ha il tuo portachiavi.
w-portachiavi = Portachiavi
w-non-hai-ancora-portachiavi-nasce = Non hai ancora un portachiavi: nasce quando crei il primo spazio cifrato (Nuovo spazio \u2192 \xABCifrato\xBB).
w-aperto-spazi-cifrati-bloccano-dopo = Aperto. Gli spazi cifrati si bloccano dopo { $blocco_minuti } minuti senza attivit\xE0.
w-chiuso = Chiuso.
w-impronta-tua-chiave-condivisione = Impronta della tua chiave per la condivisione:
w-cambia-password-portachiavi = Cambia la password del portachiavi
w-password-attuale = Password attuale
w-password-nuova = Password nuova
w-cambia-password = Cambia la password\u2026
w-chiave-recupero-nuova = Una chiave di recupero nuova
w-chiave-recupero-prima-smettera-valere = La chiave di recupero di prima smetter\xE0 di valere.
w-chiave-recupero-nuova-2 = Chiave di recupero nuova\u2026
w-blocca-tutto = Blocca tutto
w-sincronizzazione = Sincronizzazione
w-collegamento-stato-rifiutato-dal-server = Il collegamento \xE8 stato rifiutato dal server.
w-codice-scaduto-vale-dieci-minuti = Il codice \xE8 scaduto (vale dieci minuti): riprova.
w-collegamento-non-riuscito = Il collegamento non \xE8 riuscito.
w-server-sincronizzazione-tuoi-spazi-passano = Con un server di sincronizzazione i tuoi spazi passano da un computer all'altro, sempre cifrati: il server conserva solo buste che non sa aprire.
w-indirizzo-server = Indirizzo del server
w-nome-questo-computer = Nome di questo dispositivo
w-vedrai-sul-server-confermare-profilo = Lo vedrai sul server, per confermare, e nel profilo, dove potrai scollegarlo.
w-conferma-collegamento-pagina-server-aperta = Conferma il collegamento nella pagina del server che si \xE8 aperta nel browser. Controlla che il codice sia questo:
w-aprila-qui = Aprila da qui
w-attesa-conferma = In attesa della conferma\u2026
w-controllo-server = Controllo il server\u2026
w-collegata = Collegata a
w-come = come
w-allinea-portachiavi = Allinea il portachiavi
w-prova = Prova
w-scollegare-app-file-sul-computer = Scollegare l'app da { $server }? I file sul computer restano dove sono.
w-scollega = Scollega
w-stato-sincronizzato = sincronizzato
w-stato-errore = errore
w-scaricamento-in-corso = Scaricamento in corso\u2026
w-corso = in corso\u2026
w-server-non-raggiungibile-riprova-solo = server non raggiungibile: riprova da solo ogni due minuti (o subito con \xABCerca il server\xBB nel menu Scrivistorie)
w-cifrato-chiuso-sincronizza-quando-apri = cifrato e chiuso: si sincronizza quando lo apri
w-serve-portachiavi = serve il portachiavi
w-non-piu-sul-server-te = non pi\xF9 sul server per te: la copia qui resta
w-puo-modificare = pu\xF2 modificare
w-puo-commentare = pu\xF2 commentare
w-puo-leggere = pu\xF2 leggere
w-carico-spazi = Carico gli spazi\u2026
w-spazio-nome-cifrato-vedi-portachiavi = Uno spazio (il nome \xE8 cifrato: lo vedi con il portachiavi aperto)
w-sul-server-non-questo-computer = sul server, non su questo computer
w-attesa = in attesa
w-conflitti-cerca-conflitto-testo = { $conflitti } conflitti: cerca \xAB\u26A0 Conflitto\xBB nel testo
w-solo-questo-computer = solo su questo computer
w-uscire-non-riceverai-piu-modifiche = Uscire da \xAB{ $name }\xBB? Non riceverai pi\xF9 le modifiche e non potrai pi\xF9 mandarne; la copia su questo computer resta.
w-esci-dallo-spazio = Esci dallo spazio
w-controllo-sicurezza = \u26A0 Controllo di sicurezza
w-server-ha-mandato-qualcosa-non = : il server ha mandato qualcosa che non torna con il registro dello spazio. Le modifiche sospette non sono state applicate; se succede ancora, il server potrebbe essere manomesso.
w-ho-visto = Ho visto
w-modifiche-attesa-conferma-dal-registro = { $in_attesa } modifiche in attesa di conferma dal registro
w-non-sincronizzare = Non sincronizzare
w-smettere-sincronizzare-spazio-resta-questo = Smettere di sincronizzare \xAB{ $name }\xBB? Lo spazio resta su questo computer. Si pu\xF2 togliere anche dal server: gli altri computer che lo sincronizzano smetteranno di riceverlo.
w-solo-qui = Solo qui
w-togli-anche-dal-server = Togli anche dal server
w-sincronizza = Sincronizza
w-chiave-firma-cambiata = Chiave di firma cambiata
w-cio-queste-persone-mandano-chiave = : ci\xF2 che queste persone mandano con la chiave nuova risulta \xABnon verificato\xBB finch\xE9 non la accetti. Se non hanno rifatto il portachiavi, qualcuno potrebbe fingersi loro: confrontate a voce l'impronta nuova prima di accettarla.
w-prima = (prima
w-accetta-chiave-nuova = Accetta la chiave nuova
w-firma-proprietario-da-confermare = Confronta con { $who } (di persona, al telefono) l'impronta della sua chiave di firma. Con questa chiave l'app decide se una chiave nuova dello spazio viene davvero da { $who }: finch\xE9 non l'hai confrontata, un server ostile potrebbe averne data una sua.
w-ho-confrontato-impronta-firma = Ho confrontato l'impronta
w-firma-proprietario-verificata = firma di { $who } confrontata \u2713
w-firma-proprietario-non-verificata = firma di { $who } da confrontare
w-proprietario-nuovo = Il server dice che ora lo spazio \xE8 di { $who } (prima di { $before }). Se { $before } l'ha ceduto davvero, confronta con { $who } (di persona, al telefono) l'impronta della sua firma, poi accetta. Se no, il server sta barando: lascia com'\xE8.
w-accetta-proprietario = Ho confrontato l'impronta: accetta il proprietario nuovo
w-sul-server-tutto-viaggia-cifrato = Sul server tutto viaggia cifrato, anche gli spazi che qui sono in chiaro. Le modifiche partono da sole pochi secondi dopo; senza rete aspettano.
w-sincronizza-ora = Sincronizza ora
w-password-portachiavi-server = Password del portachiavi del server
w-chiave-recupero-portachiavi-server = Chiave di recupero del portachiavi del server
w-password-nuova-vale-portachiavi-tutti = La password nuova vale per il portachiavi su tutti i computer: gli altri la riceveranno dal server.
w-non-ricordo-password-uso-chiave = Non ricordo la password: uso la chiave di recupero
w-ricordo-password = Ricordo la password
w-questo-computer-c-portachiavi-diverso = Su questo computer c'\xE8 un portachiavi diverso da quello conservato sul server (per esempio, creati separatamente su due computer). Per sincronizzare gli spazi cifrati serve lo stesso portachiavi: questo computer pu\xF2 passare a quello del server. Gli spazi di qui restano apribili: ricevono lo slot del portachiavi nuovo.
w-usa-portachiavi-server = Usa il portachiavi del server
w-spazi-cifrati-non-hanno-ricevuto = { $length } spazi cifrati non hanno ricevuto lo slot: apri quelli e riprova.
w-togliere-non-ricevera-piu-niente = Togliere { $username } da \xAB{ $name }\xBB? Non ricever\xE0 pi\xF9 niente. Lo spazio prende una chiave nuova e si rimanda tutto cifrato con quella (ci vuole un momento); la copia che { $username } ha gi\xE0 sul suo computer resta sua.
w-spazio-ha-password-sua-scrivila = Lo spazio ha una password sua: scrivila per tenerla con la chiave nuova (vuota: la password si toglie, la rimetti dopo)
w-carico-persone = Carico le persone\u2026
w-puo = Pu\xF2
w-condividi-2 = Condividi
w-spazio-resta-cifrato-sua-chiave = Lo spazio resta cifrato: la sua chiave arriva solo alla persona scelta, chiusa con la sua chiave pubblica.
w-prima-volta-app-ricorda-quella = La prima volta l'app ricorda quella chiave; se un giorno cambia, avvisa e non condivide finch\xE9 non la accetti.
w-essere-sicuri-nessuno-sia-messo = Per essere sicuri che nessuno si sia messo in mezzo, confrontate l'impronta a voce.
w-aggiungi-persona = Aggiungi una persona
w-persone-2 = Persone di \xAB{ $name }\xBB
w-chiave-cambiata-se-non-ha = La chiave di { $username } \xE8 cambiata. Se non ha creato un portachiavi nuovo, qualcuno potrebbe fingersi lei.
w-prima-2 = Prima:
w-adesso = Adesso:
w-ho-confrontato-impronta-accetta-chiave = Ho confrontato l'impronta: accetta la chiave nuova
w-fatto-spazio-non-ha-piu = Fatto. Lo spazio non ha pi\xF9 la sua password: la rimetti con \xABPassword dello spazio\u2026\xBB.
w-chiave-verificata-primo-uso = \u2713 chiave verificata al primo uso
w-chiave-mai-vista-questo-computer = chiave mai vista su questo computer
w-nessuna-chiave-pubblica-sul-server = nessuna chiave pubblica sul server
w-persone-3 = Persone
w-condiviso-impronta-sua-chiave-ricordata = Condiviso con { $username }. Impronta della sua chiave, ricordata da adesso: { $impronta }
w-condiviso = Condiviso con { $username }.
w-prima-adesso = { $message }. Prima: { $v1 } \xB7 adesso: { $v2 }
w-condividere-spazio-app-dev-essere = Per condividere uno spazio l'app dev'essere collegata a un server Scrivistorie: lo spazio viaggia l\xEC, cifrato, e arriva solo alle persone che scegli.
w-collega-server = Collega a un server\u2026
w-non-sincronizza-ancora-condividerlo-va = \xAB{ $name }\xBB non si sincronizza ancora. Per condividerlo va prima sul server (cifrato, come tutto quello che va l\xEC).
w-sincronizza-condividi = Sincronizza e condividi

## Frontend (cifratura e sincronizzazione)

sync-code-valid = { $server } \xB7 il codice vale ancora { $n ->
        [one] 1 minuto
       *[other] { $n } minuti
    }. La pagina non si \xE8 aperta?
sync-server-ok = Il server risponde. Spazi sincronizzati: { $spazi }. Usati { $used }.
sync-server-ok-quota = Il server risponde. Spazi sincronizzati: { $spazi }. Usati { $used } su { $quota }.
sync-device-keyring = \xAB{ $device }\xBB, dal { $date }. La chiave del collegamento \xE8 nel portachiavi del sistema.
sync-device-file = \xAB{ $device }\xBB, dal { $date }. La chiave del collegamento \xE8 in un file leggibile solo da te (il portachiavi del sistema non c'\xE8).
sync-shared-by = condiviso da { $who } \xB7 { $role }
sync-other-person = un'altra persona
crypt-print-title = Chiave di recupero
crypt-print-heading = chiave di recupero del portachiavi
crypt-print-note = Apre gli spazi cifrati se dimentichi la password. Tienila in un posto sicuro, lontano dal computer.
crypt-printed-on = Stampata il { $date }

## Frontend (account e persone)

w-copiato = Copiato
w-testo-5 = { $browser } su { $os }
w-nome-come-ti-vedono-altri = Nome (come ti vedono gli altri)
w-salva-nome = Salva il nome
w-salvato-2 = Salvato
w-senza-mail-entri-solo-nome = Senza mail entri solo con il nome utente; servir\xE0 per ritrovare la password.
w-mail-confermata = Mail confermata.
w-mail-non-ancora-confermata-conferma = Mail non ancora confermata: la conferma arriver\xE0 per mail.
w-mail-anche-entrare = Mail (anche per entrare)
w-salva-mail = Salva la mail
w-clausole-approvate-parte-artt-1341 = Clausole approvate a parte (artt. 1341-1342 c.c.)
w-comunicazioni-tecniche = Comunicazioni tecniche
w-comunicazioni-commerciali = Comunicazioni commerciali
w-ricevo-comunicazioni-commerciali = Ricevo le comunicazioni commerciali
w-nessun-consenso-registrato-account-creato = Nessun consenso registrato (account creato con un invito).
w-password-nuova-almeno-caratteri-frase = Password nuova (almeno { $min } caratteri; una frase va benissimo)
w-cambia-password-2 = Cambia la password
w-due-password-nuove-non-coincidono = Le due password nuove non coincidono.
w-password-cambiata-altre-sessioni-sono = Password cambiata: le altre sessioni sono state chiuse.
w-scollegare-app-quel-computer-smettera = Scollegare \xAB{ $name }\xBB? L'app su quel computer smetter\xE0 di sincronizzare finch\xE9 non la colleghi di nuovo.
w-revoca = Revoca
w-questa = \xB7 questa
w-esci-tutti-altri-dispositivi = Esci da tutti gli altri dispositivi
w-sei-ultimo-amministratore-server-prima = Sei l'ultimo amministratore del server: prima di eliminare l'account rendi amministratore qualcun altro (Utenti\u2026).
w-non-hai-spazi-tuoi = Non hai spazi tuoi.
w-tuoi-commenti-tue-proposte-negli = I tuoi commenti e le tue proposte negli spazi degli altri restano, con autore \xABaccount eliminato\xBB.
w-hai-giorni-ripensarci-entrando-password = Hai { $giorni } giorni per ripensarci: entrando con la password (o dal link della mail) annulli. Poi tutto \xE8 eliminato e la mail e il nome utente tornano liberi.
w-scarica-prima-tuoi-dati = Scarica prima i tuoi dati
w-tua-password = La tua password
w-confermare-scrivi-tuo-nome-utente = Per confermare scrivi il tuo nome utente, \xAB{ $username }\xBB
w-elimina-mio-account = Elimina il mio account
w-lascia-stare = Lascia stare
w-account-eliminazione = Account in eliminazione
w-tuo-account-sara-eliminato-tuoi = Il tuo account sar\xE0 eliminato il { $data }, con i tuoi spazi. Fino ad allora puoi annullare entrando con la password o dal link che ti abbiamo mandato per mail.
w-sessioni-aperte = Sessioni aperte
w-browser-dispositivi-cui-sei-entrato = I browser e i dispositivi da cui sei entrato. Se ne vedi uno che non conosci, fallo uscire e cambia la password.
w-chiavi-api-dispositivi = Chiavi API e dispositivi
w-computer-app-collegata-collegano-sincronizzazione = I computer con l'app collegata (\u{1F4BB}: si collegano da \xABSincronizzazione\xBB nell'app, con un codice da confermare qui). Valgono finch\xE9 non li scolleghi.
w-archivio-zip-tuoi-spazi-formato = Un archivio zip con i tuoi spazi (nel formato dei file di Scrivistorie, che l'app sul computer apre), i tuoi tipi di documento e i dati dell'account: consensi, sessioni, registro.
w-scarica-miei-dati = Scarica i miei dati
w-elimina-account-tuoi-spazi-hai = Elimina l'account e i tuoi spazi. Hai 30 giorni per ripensarci.
w-riattiva = Riattiva
w-disattiva = Disattiva
w-link-scegliere-password-nuova-mandare = Un link per scegliere una password nuova, da mandare a chi l'ha dimenticata
w-nuova-password = Nuova password\u2026
w-link-password-nuova-valido-giorni = Link per una password nuova di { $username }, valido { $expires_days } giorni:
w-elimina-ora-account-spazi-senza = Elimina ora account e spazi, senza aspettare (su richiesta della persona)
w-eliminare-subito-account-suoi-spazi = Eliminare subito l'account \xAB{ $username }\xBB e i suoi spazi? Non si torna indietro.
w-elimina-subito = Elimina subito
w-utente-elimina = Elimina\u2026
w-utente-elimina-titolo = Elimina l'account con tutti i suoi dati: spazi, sessioni, computer collegati, mail. Nome utente e mail tornano liberi
w-eliminare-account-tutti-dati = Eliminare l'account \xAB{ $username }\xBB con tutti i suoi dati (spazi, anche sul server di sincronizzazione, computer collegati, mail)? Nome utente e mail tornano liberi e si potr\xE0 ricominciare da capo. Non si torna indietro.
w-account-eliminato-spazi = Account \xAB{ $username }\xBB eliminato ({ $spazi } spazi).
w-sara-eliminato = { $username } \xB7 sar\xE0 eliminato il { $v1 }
w-approva = Approva
w-toglie-iscrizione-mail-nome-utente = Toglie l'iscrizione: mail e nome utente tornano liberi
w-approvare = da approvare
w-mail-confermare = mail da confermare
w-gestisce-utenti-pacchetto-standard-non = Gestisce utenti e pacchetto standard (non vede per questo gli spazi degli altri)
w-inviti-non-ancora-usati = Inviti non ancora usati: { $pending_invites }.
w-iscrizioni-attesa = Iscrizioni in attesa
w-account-eliminazione-2 = Account in eliminazione
w-hanno-chiesto-essere-eliminati-loro = Hanno chiesto di essere eliminati: i loro spazi non si vedono; allo scadere dei 30 giorni si eliminano da soli.
w-solo-invito = Solo su invito
w-entra-solo-invito-amministratore = Si entra solo con un invito di un amministratore.
w-iscrizione-libera = Iscrizione libera
w-chiunque-iscrive-dalla-pagina-d = Chiunque si iscrive dalla pagina d'accesso, confermando la mail.
w-iscrizione-approvazione = Iscrizione con approvazione
w-chiunque-iscrive-conferma-mail-poi = Chiunque si iscrive e conferma la mail; poi un amministratore approva.
w-come-entra-questo-server = Come si entra su questo server
w-modalita-fissata-file-configurazione-server = La modalit\xE0 \xE8 fissata nel file di configurazione del server ([iscrizioni] modalita): si cambia l\xEC.
w-server-non-spedisce-mail-manca = Il server non spedisce mail (manca [mail] nel file di configurazione): senza la conferma della mail ci si iscrive solo con un invito.
w-iscrizione-chiede-accettare-termini-informativa = L'iscrizione chiede di accettare termini e informativa indicati nel file del server.
w-solo-mail = Solo mail di: { $v0 }.
w-mail-facoltativa-invito-parte-se = mail (facoltativa: l'invito parte da s\xE9)
w-crea-invito = Crea un invito
w-amministratore = per un amministratore
w-invito-mandato-valido-giorni-link = Invito{ $who } mandato a { $sent_to }, valido { $expires_days } giorni. Il link, se serve:
w-invito-valido-giorni-mandalo-chi = Invito{ $who }, valido { $expires_days } giorni: mandalo a chi deve entrare.
w-utenti = Utenti
w-iscrizioni = Iscrizioni
w-chi-disattivato-non-entra-piu = Chi \xE8 disattivato non entra pi\xF9, ma i suoi spazi restano. \xABElimina\u2026\xBB toglie invece l'account con tutti i suoi dati: nome utente e mail tornano liberi, per ricominciare da capo.
w-inviti = Inviti
w-come-amministratore = come amministratore
w-proprietario = Proprietario
## Frontend (account e persone)

ppl-unknown-program = programma sconosciuto
ppl-consent-denied = negato
ppl-consent-given = dato
ppl-consent-accepted = accettato
ppl-consent-text = testo
ppl-consent-line = { $name }: { $what } il { $date }
ppl-key-connected = collegata il { $date }
ppl-key-created = creata il { $date }
ppl-key-used = usata il { $date }
ppl-key-never = mai usata
ppl-spaces-deleted = { $n ->
        [one] Il tuo spazio sul server di sincronizzazione sar\xE0 eliminato.
       *[other] I tuoi { $n } spazi sul server di sincronizzazione saranno eliminati.
    } Le copie sul tuo computer restano.
ppl-lose-access = { $n ->
        [one] Una persona che li riceveva ne perde l'accesso.
       *[other] { $n } persone che li ricevevano ne perdono l'accesso.
    }
## Frontend (AI)

w-non-usare-piu-ai-qui = Non usare pi\xF9 l'AI qui
w-usa-ai-questo-spazio = Usa l'AI in questo spazio
w-ai-spazio-cifrato = L'AI in uno spazio cifrato
w-questo-spazio-cifrato-usi-ai = In questo spazio cifrato usi l'AI. I dialoghi si salvano cifrati, come i documenti.
w-questo-spazio-cifrato-se-usi = Questo spazio \xE8 cifrato. Se usi l'AI qui, il testo che legge (documenti, selezione, istruzioni dello spazio) va al servizio o al programma che hai scelto:
w-servizio-online-openrouter-simili-riceve = un servizio online (OpenRouter e simili) lo riceve in chiaro, come ogni testo che gli mandi;
w-agente-come-claude-code-codex = un agente come Claude Code o Codex lo riceve in chiaro e pu\xF2 tenerne una copia nelle sue cartelle;
w-modello-sul-tuo-computer-ollama = un modello sul tuo computer (Ollama) non lo manda fuori.
w-dialoghi-dell-ai-questo-spazio = I dialoghi dell'AI di questo spazio si salvano cifrati, come i documenti. La scelta vale solo su questo computer e si cambia dal menu \u22EE dello spazio (\xABL'AI in questo spazio\u2026\xBB).
w-solo-contesto = solo il contesto
w-anche-collegati = anche i collegati
w-anche-stesso-genitore = anche lo stesso genitore
w-tutto-spazio-4 = tutto lo spazio
w-tutti-spazi = tutti gli spazi
w-vai-blocco-testo = Vai al blocco { $breve } nel testo
w-risposta-non-riuscita = La risposta non \xE8 riuscita
w-risposta-fermata = Risposta fermata.
w-risposta-interrotta-programma-fermato-mentre = Risposta interrotta: il programma si \xE8 fermato mentre rispondeva.
w-risposta-stata-troncata-ha-raggiunto = La risposta \xE8 stata troncata: ha raggiunto il massimo di token.
w-modello-ha-rifiutato-rispondere = Il modello ha rifiutato di rispondere.
w-m = \${ $v0 } / \${ $v1 } per M
w-servizio = Servizio
w-cerca-modello = cerca un modello\u2026
w-modello = Modello
w-provider = Provider
w-non-configurato = { $cur } (non configurato)
w-titolo-dialogo = Titolo del dialogo
w-token-costo-dialogo = Token e costo del dialogo
w-scrivi-all-ai-invio-mandare = Scrivi all'AI\u2026 (Invio per mandare, Maiusc+Invio per andare a capo)
w-ai-puo = L'AI pu\xF2:
w-osservazioni-punti-precisi-diventano-commenti = Le osservazioni su punti precisi diventano commenti nel testo
w-riscritture-diventano-proposte-accettare-rifiutare = Le riscritture diventano proposte da accettare o rifiutare
w-subito-annulla-dialogo = Subito, con \xABAnnulla\xBB nel dialogo
w-quali-altri-documenti-ai-puo = Quali altri documenti l'AI pu\xF2 leggere da s\xE9, con i tuoi permessi
w-invia = Invia
w-aggiungi-contesto-testo-aperto-nell = Aggiungi al contesto il testo aperto nell'ultimo pannello usato
w-aggiungi-contesto-selezione-testo = Aggiungi al contesto la selezione nel testo
w-selezione = \uFF0B Selezione
w-aggiungi-contesto-documenti-dentro-testo = Aggiungi al contesto i documenti dentro il testo aperto (per esempio le scene di un capitolo)
w-aggiungi-contesto-documenti-collegati-testo = Aggiungi al contesto i documenti collegati al testo aperto (relazioni e riferimenti)
w-collegati = \uFF0B Collegati
w-questo-dialogo-non-c-piu = Questo dialogo non c'\xE8 pi\xF9.
w-dialogo-non-apre = Il dialogo non si apre: { $message }
w-annulla-dalla-cronologia-documento = \xB7 si annulla dalla cronologia del documento
w-decidere-testo-campo-cambiato = { $conflitti } da decidere una per una: il testo o il campo \xE8 cambiato
w-gia-decise-non-permesse = { $altri } gi\xE0 decise o non permesse
w-accetta-tutte = Accetta tutte
w-rifiuta-tutte = Rifiuta tutte
w-risposta-fermata-raggiunto-limite = Risposta fermata: raggiunto il limite ({ $quale }).
w-ragionamento = Ragionamento
w-sta-fermando = si sta fermando\u2026
w-scrivi-domanda-qui-sotto-testo = Scrivi una domanda qui sotto. Con \xAB\uFF0B Testo aperto\xBB l'AI legge anche il testo su cui stai lavorando.
w-selezione-2 = \u2702 selezione in { $t }
w-collegati-2 = \u{1F517} collegati a { $t }
w-togli-dal-contesto = Togli dal contesto
w-apri-prima-testo-questo-spazio = Apri prima un testo di questo spazio in un pannello.
w-seleziona-prima-pezzo-testo-pannello = Seleziona prima un pezzo di testo in un pannello.
w-token-inviare = \u2248 { $totale } token da inviare
w-dialoghi-ai = Dialoghi con l'AI
w-dialoghi-sono-tuoi-altri-non = I dialoghi sono tuoi: gli altri non li vedono e non viaggiano con lo spazio.
w-nessun-dialogo-questo-spazio = Nessun dialogo in questo spazio.
w-elimina-dialogo = Elimina il dialogo
w-elimina-davvero = Elimina davvero
w-messaggi = \xB7 { $messaggi } messaggi \xB7 { $when }
w-manca-indirizzo = Manca l'indirizzo di \xAB{ $v0 }\xBB.
w-manca-comando = Manca il comando di \xAB{ $nome }\xBB.
w-azione-rapida-non-ha-nome = Un'azione rapida non ha nome.
w-manca-istruzione = Manca l'istruzione di \xAB{ $nome }\xBB.
w-due-azioni-chiamano = Due azioni si chiamano /{ $id }.
w-chiave-salvata-scrivine-nuova-sostituirla = chiave salvata \u2014 scrivine una nuova per sostituirla
w-incolla-chiave-se-servizio-chiede = incolla la chiave, se il servizio la chiede
w-salvata-portachiavi = salvata nel portachiavi
w-esempio-openrouter-ollama-llama-cpp = per esempio OpenRouter, Ollama, llama.cpp
w-indirizzo-base = Indirizzo di base
w-salva-chiave = Salva la chiave
w-provo = Provo\u2026
w-non-riesco-collegarmi = Non riesco a collegarmi: { $message }
w-prova-connessione = Prova la connessione
w-rimuovi = Rimuovi
w-nessun-servizio-aggiungine-serve-suo = Nessun servizio. Aggiungine uno: serve il suo indirizzo di base e, se lo chiede, la chiave.
w-non-trova-path-installalo-indica = \xAB{ $comando }\xBB non si trova nel PATH: installalo, o indica il percorso completo.
w-usa-scrivistorie = Usa in Scrivistorie
w-agente = Agente
w-comando = Comando
w-controlla-quando-salvi = Si controlla quando salvi.
w-argomenti = Argomenti
w-esempio-acp = per esempio --acp
w-proposta-accettare = Proposta da accettare
w-applica-subito-se-puoi-modificare = Applica subito (se puoi modificare il testo)
w-nuovo-documento-figlio = Nuovo documento figlio
w-commenti-testo = Commenti nel testo
w-solo-risposta-dialogo = Solo risposta nel dialogo
w-azione-nuova = Azione nuova
w-istruzione = Istruzione
w-segnaposto-testo-selezionato-documento-risposta = Segnaposto: {"{"}selezione{"}"} (il testo selezionato), {"{"}titolo{"}"} (del documento), {"{"}richiesta{"}"} (la risposta alla domanda, o il resto dopo /nome). La selezione e i suoi blocchi arrivano comunque nel contesto.
w-risultato = Risultato
w-domanda-prima-partire = Domanda prima di partire
w-facoltativa-esempio-lingua = facoltativa, per esempio \xABIn che lingua?\xBB
w-motore = Motore
w-menu = Nel menu \u2728
w-servizi-compatibili-openai-chat-completions = Servizi compatibili OpenAI (Chat Completions): OpenRouter, Ollama, llama.cpp, LM Studio, OpenAI, Mistral\u2026 Le chiavi vanno nel portachiavi del sistema, non nel file di configurazione.
w-aggiungi-servizio = \uFF0B Aggiungi un servizio
w-agenti-parlano-acp-tuo-accesso = Agenti che parlano ACP, con il tuo accesso: Claude Code (claude-agent-acp), Codex (codex-acp), Gemini CLI, OpenCode, Goose\u2026 Si avviano in una cartella vuota e ricevono solo gli strumenti di Scrivistorie; a ogni altra richiesta (file, terminale, web) Scrivistorie risponde di no. \xC8 una limitazione, non un isolamento: un agente potrebbe comunque usare i suoi strumenti senza chiedere.
w-aggiungi-altro-agente = \uFF0B Aggiungi un altro agente
w-motore-modello-predefiniti = Motore e modello predefiniti
w-usano-quando-crei-dialogo-ogni = Si usano quando crei un dialogo; in ogni dialogo puoi cambiarli dalla testata. Il provider si sceglie quando il servizio ne elenca pi\xF9 d'uno (OpenRouter).
w-azioni-rapide = Azioni rapide
w-menu-selezione-come-nome-dialogo = Nel menu \u2728 della selezione e come /nome nel dialogo. Ognuna apre un dialogo con la sua istruzione. Il risultato qui \xE8 quello di /nome; nel menu \u2728 lo si sceglie ogni volta.
w-aggiungi-azione = \uFF0B Aggiungi un'azione
w-ripristina-quelle-predefinite = Ripristina quelle predefinite
w-limiti = Limiti
w-spesa-conta-solo-costi-servizi = La spesa conta solo i costi che i servizi dichiarano, nella loro valuta; i servizi locali di solito non ne dichiarano.
w-giri-strumenti-risposta = Giri di strumenti per risposta
w-durata-massima-risposta-secondi = Durata massima di una risposta (secondi)
w-spesa-massima-risposta = Spesa massima per risposta
w-spesa-massima-dialogo = Spesa massima per dialogo
w-spesa-massima-giorno = Spesa massima al giorno
w-proposte-accettare = Proposte da accettare
w-testo-nuovo-posto-selezione = Testo nuovo al posto della selezione
w-risposta-dialogo = Risposta nel dialogo
w-risultato-2 = Il risultato
w-non-hai-permesso = Non hai il permesso
w-vai = Vai
w-nessuna-azione-rapida-aggiungile-nelle = Nessuna azione rapida: aggiungile nelle impostazioni dell'AI.
w-azioni-rapide-dell-ai = Azioni rapide dell'AI
w-sulla-selezione = \u2728 Sulla selezione
w-consumi-dell-ai = Consumi dell'AI
w-risposta = per risposta { $spesa }
w-dialogo-2 = per dialogo { $spesa_dialogo }
w-giorno = al giorno { $spesa_giorno }
w-tue-chiamate-token-costi-come = Le tue chiamate, con i token e i costi come li dichiarano i servizi (chi non dichiara il costo resta \xABsenza costo\xBB).
w-limiti-spesa = Limiti di spesa: { $v0 }.
w-nessun-limite-spesa-impostano-nelle = Nessun limite di spesa: si impostano nelle impostazioni dell'AI.
w-ancora-nessuna-chiamata = Ancora nessuna chiamata.
w-spazio = Per spazio
w-chiamate = Chiamate
w-token-out = Token (in / out)
w-costo = Costo
w-giorno-2 = Per giorno
w-giorno-3 = Giorno
w-ultime-chiamate = Ultime chiamate
w-esito = Esito
w-istruzioni-ai = Istruzioni per l'AI
w-esempio-romanzo-terza-persona-passato = Per esempio: \xABRomanzo in terza persona, al passato. Italiano senza anglicismi. I nomi dei personaggi non si cambiano.\xBB
w-istruzioni-ai-2 = Istruzioni per l'AI \xB7 { $v0 }
w-valgono-tutti-dialoghi-azioni-rapide = Valgono per tutti i dialoghi e le azioni rapide in questo spazio, di chiunque. Viaggiano con lo spazio.
w-scrive-proprietario-dello-spazio-valgono = Le scrive il proprietario dello spazio; valgono per tutti i dialoghi in questo spazio.
w-istruzioni-salvate = Istruzioni salvate.

## Frontend (AI)

ai-card-applied = \u2713 { $n ->
        [one] 1 modifica applicata
       *[other] { $n } modifiche applicate
    } a \xAB{ $title }\xBB
ai-text = testo
ai-n-proposals = { $n ->
        [one] 1 proposta
       *[other] { $n } proposte
    }
ai-n-comments = { $n ->
        [one] 1 commento
       *[other] { $n } commenti
    }
ai-n-accepted = { $n } accettate
ai-n-rejected = { $n } rifiutate
ai-card-on = { $icon } { $what } su \xAB{ $title }\xBB

## Frontend (menu e dialoghi)

rm-imported = Importati { $n ->
        [one] 1 elemento
       *[other] { $n } elementi
    }.
rm-space-deleted = Spazio \xAB{ $name }\xBB eliminato: { $n ->
        [one] 1 elemento spostato
       *[other] { $n } elementi spostati
    } nel cestino.
rm-with-children = {" "}con { $n ->
        [one] 1 figlio
       *[other] { $n } figli
    }
rm-deleted = Eliminati { $n ->
        [one] 1 elemento
       *[other] { $n } elementi
    }.

## Frontend

w-disponibile = disponibile { $v0 }%
w-agente-2 = { $v0 } \xB7 agente
w-qualsiasi-provider = Qualsiasi provider ({ $length })
w-leggere = leggere
w-testo-aperto = \uFF0B Testo aperto
w-figli = \uFF0B Figli
w-dentro-2 = \u{1F4C1} dentro { $t }
w-impostazioni-dell-ai = Impostazioni dell'AI
w-servizio-senza-nome = servizio senza nome
w-servizio-compatibile-openai = Servizio compatibile OpenAI
w-chiave = Chiave ({ $keyStatus })
w-trovato = Trovato: { $found }
w-quello-predefinito = quello predefinito
w-servizi-via-api = Servizi via API
w-agenti-cli = Agenti CLI
w-impostazioni-dell-ai-salvate = Impostazioni dell'AI salvate.
w-errore = errore { $status }
w-leggi-archivio = Leggi l'archivio
w-cartella-indirizzo-dell-archivio = Cartella o indirizzo dell'archivio
w-verifica-automatica-fatta = \u2713 Verifica automatica fatta
w-torna = Torna a { $DEFAULT_CARTELLA }
w-sposta-dentro = Sposta \xAB{ $nome }\xBB dentro
w-sposta-3 = sposta\u2026
w-cifra = Cifra \xAB{ $name }\xBB
w-maiuscole-accenti-contano-alt-c = Maiuscole e accenti contano (Alt+C)
w-parola-intera-alt-w = Parola intera (Alt+W)
w-espressione-regolare-alt-r = Espressione regolare (Alt+R)
w-sostituisci-ctrl-h = Sostituisci (Ctrl+H)
w-precedente-maiusc-invio = Precedente (Maiusc+Invio)
w-successivo-invio = Successivo (Invio)
w-chiudi-esc = Chiudi (Esc)
w-1-sostituito = 1 sostituito
w-contiene-altri-file = contiene altri file
w-crea-usala = Crea \xAB{ $name }\xBB e usala
w-togli-dall-elenco = Togli dall'elenco
w-configurazione = Configurazione: { $config }
w-scrivistorie-spento = Scrivistorie \u2014 spento
w-trova = trova\u2026
w-blocchi-uguali = \u2026 { $equal } blocchi uguali \u2026
w-parole-cambiate = { $changed } parole cambiate
w-parole = { $words } parole
w-mostra-anche-blocchi-uguali = mostra anche i blocchi uguali
w-versione-eliminata-2 = Versione \xAB{ $name }\xBB eliminata.
w-versione-salvata = Versione \xAB{ $name }\xBB salvata.
w-descrivi-immagine-testo-alternativo = Descrivi l'immagine (testo alternativo)
w-testo-lungo = testo lungo
w-scelta-multipla = scelta multipla
w-indirizzo-web = indirizzo web
w-campo-nuovo = \u2192 campo nuovo \xAB{ $name }\xBB ({ $v1 })
w-caricamento = caricamento\u2026
w-salvataggio = salvataggio\u2026
w-errore-2 = Errore { $status }
w-pacchetto-standard-versione = Pacchetto standard: versione { $version }
w-tabella = Tabella \xB7 { $v0 }
w-sul-campo = sul campo \xAB{ $campo }\xBB
w-creato = Creato { $type }: { $title }
w-3-brumaio-312-brumaio-312 = 3 Brumaio 312, Brumaio 312 o 312
w-elemento-2 = l'elemento
w-niente = (niente)
w-applica-unione = Applica l'unione
w-tieni = Tieni: { $v0 }
w-documento-dell-anteprima = Documento dell'anteprima
w-ripristina-originale = Ripristina l'originale
w-nuovo-modello = + Nuovo modello\u2026
w-fornito-modificato = fornito, modificato
w-pagina = Pagina { $length }
w-1-pagina = 1 pagina.
w-pagine = { $total } pagine.
w-copia-2 = { $name } (copia)
w-famiglie-disponibili = Famiglie disponibili ({ $length }): { $v1 }.
w-pagina-2 = a pagina { $v0 }
w-alle-pagine = alle pagine { $v0 }
w-esportato-ma-controlla = Esportato, ma controlla
w-entrato = entrato { $v0 }
w-ultimo-uso = ultimo uso { $v0 }
w-elimina-account = Elimina l'account\u2026
w-elimina-account-2 = Elimina l'account
w-senza-mail = senza mail
w-ultimo-accesso = ultimo accesso { $v0 }
w-mai-entrato = mai entrato
w-amministratore-2 = amministratore
w-condividi-3 = Condividi \xAB{ $title }\xBB
w-crea = Crea \xAB{ $v0 }\xBB
w-nuovo = nuovo { $label }
w-percorso-copiato = Percorso copiato: { $path }
w-spazio-eliminato = Spazio \xAB{ $name }\xBB eliminato.
w-scaricamento-dell-immagine = Scaricamento dell'immagine\u2026
w-caricamento-dell-immagine = Caricamento dell'immagine\u2026
w-suggerimenti-inviati = { $length } suggerimenti inviati.
w-storie-esempio-it = storie.esempio.it
w-togli-accesso = Togli l'accesso
w-nome-utente-mail-sul-server = Nome utente (o mail) sul server
w-condividi-4 = Condividi \xAB{ $name }\xBB
w-filtra-2 = filtra\u2026
w-senza-valore = { $label }: senza valore
w-voci = { $length } voci
w-finisce = finisce \xAB{ $name }\xBB
w-paragrafo = { $type_label } \xB7 paragrafo
w-senza-valore-2 = senza valore

## Frontend

ai-card-created = \u{1F4C4} { $n ->
        [one] 1 documento nuovo
       *[other] { $n } documenti nuovi
    } dentro \xAB{ $title }\xBB
ai-connected = Collegato: { $n } modelli disponibili.
ai-connected-examples = Collegato: { $n } modelli disponibili (per esempio { $examples }).
ppl-username = Nome utente: { $username }
ppl-username-admin = Nome utente: { $username } \xB7 amministratore
rm-trash-emptied = Cestino svuotato: { $n ->
        [one] 1 elemento eliminato
       *[other] { $n } elementi eliminati
    }.
pages-with-chars = Cartelle ({ $n } caratteri)

## Frontend

ai-engine-not-found = { $name } (non trovato)
ai-engine-no-key = { $name } (manca la chiave)
ai-can-comment = commentare il testo
ai-can-propose = proporre modifiche
ai-can-label = assegnare tag e categorie
git-commits = { $n ->
        [one] 1 commit nuovo
       *[other] { $n } commit nuovi
    }.
git-commits-history = { $n ->
        [one] 1 commit nuovo
       *[other] { $n } commit nuovi
    }, di cui { $rev } dalla cronologia.
git-spaces = { $n ->
        [one] 1 spazio
       *[other] { $n } spazi
    }.
git-spaces-encrypted = { $n ->
        [one] 1 spazio
       *[other] { $n } spazi
    } (quelli cifrati restano cifrati).
git-imported = { $n ->
        [one] 1 spazio importato
       *[other] { $n } spazi importati
    }
git-imported-replaced = { $n ->
        [one] 1 spazio importato
       *[other] { $n } spazi importati
    } ({ $replaced } sostituiti)
graph-linked-outside = { $n ->
        [one] 1 collegato fuori
       *[other] { $n } collegati fuori
    }
tab-table = Tabella
sugg-accepted-n = { $n ->
        [one] 1 suggerimento accettato
       *[other] { $n } suggerimenti accettati
    }.
sugg-accepted-n-left = { $n ->
        [one] 1 suggerimento accettato
       *[other] { $n } suggerimenti accettati
    }; { $left } da unire uno per uno (il testo \xE8 cambiato).
sugg-rejected-n = { $n ->
        [one] 1 suggerimento rifiutato
       *[other] { $n } suggerimenti rifiutati
    }.
tpl-family-name = Nome della famiglia
ppl-email-unconfirmed = { $email } (non confermata)

## Frontend (main.js)

import-fields-created = , { $count } { $n ->
        [one] campo nuovo
       *[other] campi nuovi
    } nello schema

## Duplicare, copiare e incollare (copia.js)
copy-duplicate = Duplica
copy-copy = Copia
copy-paste-inside = Incolla \xAB{ $title }\xBB qui dentro
copy-paste-after = Incolla \xAB{ $title }\xBB dopo questo
copy-paste-here = Incolla \xAB{ $title }\xBB qui
copy-ask-duplicate = \xAB{ $title }\xBB contiene altri elementi. Duplicare anche tutto ci\xF2 che contiene?
copy-ask-copy = \xAB{ $title }\xBB contiene altri elementi. Copiare anche tutto ci\xF2 che contiene?
copy-only-item = Solo questo elemento
copy-whole-tree = Con tutto il contenuto
copy-copied = Copiato \xAB{ $title }\xBB: incollalo dal menu \u22EE di un elemento o di uno spazio.
copy-copied-tree = Copiato \xAB{ $title }\xBB con tutto il contenuto: incollalo dal menu \u22EE di un elemento o di uno spazio.
copy-busy = Copia di \xAB{ $title }\xBB\u2026
copy-failed = Copia non riuscita: { $message }
copy-done = { $n ->
        [one] Fatta la copia di \xAB{ $title }\xBB.
       *[other] Fatta la copia di \xAB{ $title }\xBB ({ $n } elementi).
    }
copy-done-space = { $n ->
        [one] Fatta la copia di \xAB{ $title }\xBB in \xAB{ $space }\xBB.
       *[other] Fatta la copia di \xAB{ $title }\xBB in \xAB{ $space }\xBB ({ $n } elementi).
    }

## Conflitti di sincronizzazione nel testo (conflitti.js)
conflict-local = Questo computer
conflict-remote = Arrivato da un altro computer
conflict-keep-local = Tieni quella di questo computer
conflict-keep-remote = Tieni quella arrivata
conflict-keep-both = Tieni tutte e due
conflict-resolved = Conflitto risolto.

## Segnalibri (segnalibri.js)
tb-bookmark = Segnalibro: sulla parola selezionata o sul punto del cursore
bm-new = Nuovo segnalibro
bm-edit = Segnalibro
bm-title = Titolo
bm-title-placeholder = facoltativo
bm-color = Colore
bm-point-hint = Sul punto dov'\xE8 il cursore.
bm-add = Aggiungi
bm-save = Salva
bm-added = Segnalibro aggiunto: \xE8 nella colonna di destra.
bm-readonly = Questo testo si pu\xF2 solo leggere: niente segnalibri.
bm-in-review = In modalit\xE0 revisione i segnalibri non si aggiungono: esci prima dalla revisione.
bm-select-text = Seleziona una parola, o lascia solo il cursore nel punto.
bm-color-giallo = giallo
bm-color-verde = verde
bm-color-azzurro = azzurro
bm-color-viola = viola
bm-color-rosa = rosa
bm-color-arancio = arancio

## Controllo ortografico (correttore.js)
spell-loading = Suggerimenti\u2026
spell-no-suggestions = Nessun suggerimento
spell-add = Aggiungi \xAB{ $word }\xBB al dizionario
spell-added = \xAB{ $word }\xBB aggiunta al tuo dizionario.
spell-ignore = Ignora
spell-dictionaries = Dizionari\u2026
spell-on = Controllo ortografico acceso.
spell-off = Controllo ortografico spento.
spell-missing = Nessun dizionario per { $lang }: le parole non si controllano.
spell-dictionaries-title = Dizionari
spell-dictionaries-intro = I dizionari di LibreOffice: scarica quelli delle lingue in cui scrivi. Si usano anche quelli gi\xE0 installati nel sistema.
spell-dictionaries-where = Cartella dei dizionari: { $dir }
spell-dict-installed = scaricato
spell-dict-system = del sistema
spell-dict-download = Scarica
spell-dict-downloading = Scarico\u2026
spell-dict-remove = Togli
spell-dict-done = Dizionario scaricato: { $name }.
spell-words-title = Le tue parole
spell-words-none = Nessuna parola aggiunta: si aggiungono con il tasto destro su una parola sottolineata.
spell-word-remove = Togli dal dizionario
spell-close = Chiudi

# Documenti condivisi (fase 10.8b)
docshare-shared-by = documenti condivisi da { $who } \xB7 { $role }
docshare-needs-link = Per condividere un documento l'app dev'essere collegata a un server Scrivistorie: il documento viaggia l\xEC, cifrato, e arriva solo alle persone che scegli.
docshare-intro = La persona riceve questo documento con tutto quello che contiene (anche ci\xF2 che aggiungerai dopo) e i commenti, non il resto dello spazio. Il ruolo vale per questo documento: alla stessa persona puoi dare ruoli diversi su documenti diversi.
docshare-note = Il documento resta cifrato: alla persona arrivano solo le chiavi di questi documenti, chiuse con la sua chiave pubblica. Togliendolo, ci\xF2 che scrivi dopo ha chiavi nuove.
docshare-perm-note = I permessi valgono per tutti i documenti di questo spazio condivisi con la persona.
docshare-nobody = Questo documento non \xE8 condiviso con nessuno.
docshare-remove-confirm = Togliere \xAB{ $title }\xBB a { $username }? Non ricever\xE0 pi\xF9 le modifiche; la copia sul suo computer resta.
docshare-from = da \xAB{ $title }\xBB
docshare-not-yours = Questi documenti sono condivisi con te: solo chi li ha condivisi pu\xF2 condividerli con altre persone.
sync-unlinked-copy = sul server \xE8 di { $who }, che lo condivide con te, ma questa copia non \xE8 collegata (viene da un'altra cartella o da un altro account?): per riceverlo, scaricalo in un'istanza con una cartella di lavoro sua

w-perm-condivide = pu\xF2 condividere con altri
w-perm-condivide-nota = Con \xABpu\xF2 condividere\xBB chi riceve pu\xF2 chiedere di condividere questi documenti con altre persone, con al pi\xF9 il suo ruolo e i suoi permessi: la condivisione la fa la tua app al suo giro di sincronizzazione (le chiavi le ha solo lei).
docshare-ask-intro = Questi documenti te li ha condivisi { $owner }. Puoi chiedere di condividerli con altre persone, al pi\xF9 con il tuo ruolo ({ $role }): la condivisione la fa l'app di { $owner } al suo prossimo giro di sincronizzazione, perch\xE9 le chiavi le ha solo lei. Fino ad allora la richiesta aspetta.
docshare-ask-button = Chiedi di condividere
docshare-ask-sent = Richiesta mandata: { $username } ricever\xE0 il documento quando l'app di { $owner } si sincronizza.
docshare-ask-pending = Richieste in attesa
docshare-ask-done = Richieste applicate
docshare-ask-none = Nessuna richiesta in attesa.
docshare-ask-withdraw = Ritira
docshare-esito-ok = condiviso
docshare-esito-ok_senza_permessi = condiviso, ma senza i permessi chiesti: la persona ha gi\xE0 altri documenti di questo spazio, e varrebbero anche per quelli; pu\xF2 darli il proprietario
docshare-esito-ruolo = non fatta: ruolo pi\xF9 alto del tuo
docshare-esito-non_condiviso = non fatta: il documento non \xE8 pi\xF9 condiviso con te
docshare-esito-permesso = non fatta: il permesso di esportare non ce l'hai
docshare-esito-sconosciuto = non fatta: persona non trovata
docshare-esito-vede_spazio = non serve: vede gi\xE0 tutto lo spazio
docshare-esito-senza_chiave = non fatta: la persona non ha ancora collegato l'app
docshare-esito-chiave_diversa = non fatta: la chiave della persona che vedi tu non \xE8 quella che vede il proprietario (confrontate le impronte)
docshare-esito-chiave_cambiata = non fatta: per il proprietario la chiave della persona \xE8 cambiata

w-cedi-spazio = Cedi lo spazio\u2026
w-cedi-spazio-domanda = Cedere \xAB{ $name }\xBB a { $username }? Diventa sua quando accetta dalla sua app: da allora lo spazio conta nel suo spazio sul server e solo lei sceglie chi entra. Tu che cosa diventi? Se esci, quando accetta la copia su questo computer si elimina.
w-cedi-resto-editor = Resto e modifico
w-cedi-resto-lettore = Resto e leggo
w-cedi-esco = Esco dallo spazio
w-cedi-in-attesa = In attesa che { $username } accetti lo spazio. Poi tu: { $resta }.
w-cedi-resta-editor = resti e modifichi
w-cedi-resta-commentatore = resti e commenti
w-cedi-resta-lettore = resti e leggi
w-cedi-resta-esce = esci (lo spazio prende una chiave nuova e, quando accetta, la copia sul tuo computer si elimina)
w-cedi-ritira = Ritira l'offerta
w-cessione-per-te = { $who } ti cede \xAB{ $name }\xBB: accettando ne diventi proprietario.
w-cessione-accetta = Accetta lo spazio
w-cessione-rifiuta = Rifiuta
w-cessione-scarica = { $who } ti cede questo spazio: scaricalo, poi accettalo da qui.

docshare-give = Cedi il documento\u2026
docshare-give-question = Cedere \xAB{ $title }\xBB a { $username }? Lo porter\xE0 in uno spazio suo, con ci\xF2 che contiene e i commenti, e da qui uscir\xE0: chi lo riceveva da te non lo avr\xE0 pi\xF9 (potr\xE0 condividerlo { $username }). Tu lo riceverai di nuovo da { $username }. Con che ruolo?
docshare-give-pending = In attesa che { $username } accetti il documento. Poi tu: { $resta }.
docshare-give-done = { $username } ha accettato: al prossimo giro il documento esce da questo spazio e ti arriva condiviso da { $username }.
docshare-offer-for-you = { $who } ti cede \xAB{ $title }\xBB: lo porti in uno spazio tuo, e { $who } lo ricever\xE0 da te ({ $role }).
docshare-offer-a-doc = un documento
docshare-offer-where = Dove:
docshare-offer-no-space = Prima sincronizza uno spazio tuo dove metterlo.
w-cessione-accetta-doc = Prendi il documento

# Offerte per chi usa l'app: spazi e documenti condivisi o ceduti (offerte.js, 1 dicembre 2026).
offer-section = Condivisioni e cessioni per te
offer-title-share = Uno spazio condiviso con te
offer-title-docs = Documenti condivisi con te
offer-title-handover = Uno spazio ceduto a te
offer-title-doc = Un documento ceduto a te
offer-share = { $who } ha condiviso con te \xAB{ $name }\xBB ({ $role }). Lo scarichi su questo computer?
offer-docs = { $who } ha condiviso con te dei documenti ({ $role }). Li scarichi su questo computer?
offer-unnamed = uno spazio
offer-later = Pi\xF9 tardi
offer-open-sync = Scegli dove metterlo\u2026
offer-download-accept = Scarica e accetta
offer-refuse-confirm = Rifiutare \xAB{ $name }\xBB? Non ne farai pi\xF9 parte: per riaverlo, { $who } dovr\xE0 condividerlo di nuovo.
offer-downloaded = \xAB{ $name }\xBB \xE8 su questo computer.
offer-refused = Hai rifiutato \xAB{ $name }\xBB.
offer-left = Non fai pi\xF9 parte di \xAB{ $name }\xBB.
offer-handover-done = \xAB{ $name }\xBB ora \xE8 tuo.
offer-handover-refused = Hai rifiutato la cessione di \xAB{ $name }\xBB.
offer-doc-taken = \xAB{ $title }\xBB ora \xE8 tuo.
offer-doc-refused = Hai rifiutato \xAB{ $title }\xBB.
offer-sent = Hai offerto \xAB{ $name }\xBB a { $username }: diventa suo quando accetta dalla sua app.
offer-doc-sent = Hai offerto \xAB{ $title }\xBB a { $username }: diventa suo quando lo accetta dalla sua app.
offer-handed-over = \xAB{ $name }\xBB ora \xE8 di { $to }: la copia su questo computer \xE8 eliminata.
w-quota-usato-su = { $usato } di { $quota }
w-quota-usato-senza-limite = { $usato }, senza limite
w-quota-titolo = Spazio sul server di sincronizzazione, in MB: vuoto per la quota del server, 0 per nessun limite
w-quota-non-valida = la quota \xE8 un numero intero di MB (vuoto per quella del server)
ch-voce = Elimina la cronologia\u2026
ch-titolo-breve = Elimina la cronologia
ch-titolo = Elimina la cronologia di \xAB{ $title }\xBB
ch-quali = Di quali elementi
ch-solo-elemento = Solo \xAB{ $title }\xBB
ch-anche-contenuti = Anche ci\xF2 che contiene ({ $n ->
    [one] un elemento
   *[other] { $n } elementi
  })
ch-dove = Dove
ch-dal-server = Dal server
ch-dal-server-aiuto = libera la quota; su questo computer resta, dagli altri computer collegati sparisce
ch-da-qui = Da questo computer
ch-da-qui-aiuto = il server la tiene e non torna qui
ch-ovunque = Da questo computer e dal server
ch-ovunque-aiuto = sparisce del tutto
ch-qui-uso = Su questo computer: { $n ->
    [one] una revisione
   *[other] { $n } revisioni
  } ({ $size }).
ch-server-uso = Sul server: { $n ->
    [one] una revisione
   *[other] { $n } revisioni
  }.
ch-non-sincronizzato = Lo spazio non si sincronizza: solo da questo computer.
ch-nota = Il testo e chi l'ha scritto restano; si perdono le versioni salvate e le modifiche nel tempo. Dalla prossima modifica la cronologia riparte.
ch-elimina = Elimina la cronologia
ch-in-corso = Eliminazione della cronologia\u2026
ch-fatto = Cronologia eliminata: { $n } revisioni qui ({ $size }), { $server } dal server.
tree-reveal-locked = Lo spazio \xE8 cifrato e bloccato: aprilo prima per vederne l'albero.
tree-reveal-failed = Non trovo dove sta nell'albero: { $message }
tree-reveal-not-found = L'elemento non si vede nell'albero (forse un filtro o un ramo non condiviso).

# Dividere un documento in figli (6 dicembre 2026)
split-menu = Dividi\u2026
split-title = Dividi \xAB{ $title }\xBB
split-break = Stacco
split-heading = Titolo { $n }
split-scene = Cambio scena
split-type = Tipo dei figli
split-stays = { $n ->
    [one] (resta qui: un blocco prima del primo stacco)
   *[other] (resta qui: { $n } blocchi prima del primo stacco)
}
split-words = { $n ->
    [one] una parola
   *[other] { $n } parole
}
split-note = Il testo dei figli resta nel documento come proposta da eliminare: decidi tu, uno per volta, dopo averlo confrontato.
split-do = Dividi
split-busy = Divido \xAB{ $title }\xBB\u2026
split-done = { $n ->
    [one] Creato un figlio
   *[other] Creati { $n } figli
}
split-none = In questo documento non ci sono titoli n\xE9 cambi di scena da cui dividere.
sugg-action-range = { $n ->
    [one] eliminare un blocco
   *[other] eliminare { $n } blocchi
}
sugg-action-range-copied = { $n ->
    [one] eliminare un blocco, copiato in \xAB{ $title }\xBB
   *[other] eliminare { $n } blocchi, copiati in \xAB{ $title }\xBB
}
sugg-open-copy = Apri \xAB{ $title }\xBB
sugg-open-copy-untitled = Apri la copia
sugg-range-changed = Il testo \xE8 cambiato

## Lingue dell'interfaccia (Vista \u2192 Lingue\u2026)

lingue-titolo = Lingue
lingue-intro = Le lingue dell'interfaccia: quelle incorporate e i pacchetti installati. Un pacchetto si installa da un file \xAB.lingua.json\xBB.
lingue-incorporata = incorporata
lingue-ufficiale = ufficiale
lingue-non-ufficiale = non ufficiale
lingue-versione = versione { $versione }
lingue-completezza = { $percento }% tradotto
lingue-togli = Togli
lingue-guasti-titolo = File che non si caricano
lingue-catalogo-titolo = Dal catalogo
lingue-catalogo-aggiorna = Aggiorna l'elenco
lingue-catalogo-carico = Carico il catalogo\u2026
lingue-catalogo-vuoto = Il catalogo non ha lingue.
lingue-catalogo-installa = Installa
lingue-catalogo-aggiorna-lingua = Aggiorna
lingue-catalogo-gia = gi\xE0 installata
lingue-catalogo-piu-nuova = hai gi\xE0 la versione { $versione }
lingue-installa-file = Installa da file\u2026
lingue-base-scarica = Scarica il pacchetto base\u2026
lingue-base-salvato = Pacchetto base salvato
lingue-installa-comunque = Installa comunque
lingue-annulla = Annulla
lingue-non-ufficiale-avviso = Questo pacchetto non \xE8 firmato dal progetto Scrivistorie: i suoi testi potrebbero essere sbagliati o ingannevoli.
`;var Pe=`# Scrivistorie interface texts, in English. The reference is it.ftl: same identifiers.
# Fluent format (https://projectfluent.org), shared by the server and the frontend (docs/lingua.md).


## Menu

folder-badge-title = Working folder: { $path } \u2014 click to change it
empty-link-hint = In the text, type <kbd>[[</kbd> to link a character, a place or any other item.
lang-ui = Interface language
lang-unofficial = (unofficial)
menu-home = Home (all spaces)
menu-folders = Working folders\u2026
menu-schema = Types and fields\u2026
menu-sync = Synchronization\u2026
menu-sync-search-title = Try the sync server now (on its own it retries every two minutes if it did not answer at startup)
menu-sync-search = Look for the server
menu-keyring = Keyring\u2026
menu-lock-all = Lock the encrypted spaces
menu-users = Users\u2026
menu-shutdown = Quit Scrivistorie\u2026
menu-file = File
menu-new-object = New item\u2026
menu-new-space = New space\u2026
menu-import-markdown = Import a Markdown folder\u2026
menu-import-package-title = A .scst file exported from another space
menu-import-package = Import a Scrivistorie package\u2026
menu-export = Export the active document\u2026
menu-git-title = All spaces in a git repository, with their history; or the spaces of an archive brought back here
menu-git = Git archive\u2026
menu-templates-title = How the PDF looks: create and edit templates with a preview, and add fonts
menu-templates = Page layout templates\u2026
menu-save-version = Save a version of the active document\u2026
menu-history = History and versions of the active document\u2026
menu-edit = Edit
menu-undo = Undo
menu-redo = Redo
menu-find = Find in document
menu-replace = Find and replace
menu-view = View
menu-toggle-left = Show or hide the left column
menu-toggle-right = Show or hide the details
menu-split-right = Split right
menu-split-down = Split down
menu-graph = Item graph
menu-graph-space = Space graph
menu-timeline-title = Scenes and paragraphs with a story date, in calendar order
menu-timeline = Timeline
menu-cartella-title = How many characters (with spaces) a standard page counts for in the text statistics
menu-cartella = Characters per page\u2026
menu-authors-title = Colour the blocks by who wrote them (in documents you can edit)
menu-authors = Show authors
menu-width-narrow = Narrow page
menu-width-medium = Medium page
menu-width-full = Full page (the whole pane)
menu-theme-auto = Automatic theme (like the system)
menu-theme-light = Light theme
menu-theme-dark = Dark theme
menu-ai-new-title = A conversation with the AI next to the open text
menu-ai-new = New conversation
menu-ai-list = Conversations in this space\u2026
menu-ai-instructions-title = Instructions that apply to every conversation in the space
menu-ai-instructions = Space instructions\u2026
menu-ai-usage-title = Calls, tokens and costs, per space and per day
menu-ai-usage = Usage\u2026
menu-ai-settings = AI settings\u2026
menu-categories = Categories
menu-categories-manage-title = Build the category tree: your own, and the public ones if you are an administrator
menu-categories-manage = Manage categories\u2026
menu-categories-browse = Browse by categories and tags
menu-spaces = Spaces
menu-spaces-list = List of spaces
menu-search = Search
theme-toggle-title = Change theme
logout = Log out
user-title = User
tab-tree = Tree
tab-types = Types
tab-search = Search
new-space-button = + New space
search-placeholder = Search texts and titles\u2026
empty-open = Open an item from the tree, or create a new one.
details-empty = No active document.

## Finestre

schema-title = Types and fields
close = Close
new-object-title = New item
inside = Inside:
type = Type
other-type = Other\u2026
type-name = Type name
type-name-placeholder = for example: faction
title = Title
cancel = Cancel
create = Create
export-title = Export
export-item = Item:
export-what = What to export
export-scope-tree = The item with all its children (for example a whole novel)
export-scope-single = Only this item
export-with-children = With children
export-toc = Table of contents of the chapters and sections with a title
export-one-file = A single file
export-split = One file per child, collected in a .zip archive
export-split-hint = With one file per child, each is a document of its own (for example one short story per file); the item's own text, if any, gets a file of its own.
export-format = Format
export-fmt-docx = Word (.docx), for InDesign and Word: text, structure and styles
export-fmt-odt = OpenDocument (ODT)
export-fmt-epub = EPUB (.epub), e-book
export-fmt-html = HTML (.html), a web page
export-fmt-tex = LaTeX (.tex), to compile with pdfLaTeX, XeLaTeX or LuaLaTeX
export-fmt-typ = Typst (.typ), the source of the PDF
export-fmt-scst = Scrivistorie package (.scst), to import into another space
export-package-note = The items in Scrivistorie's format, with fields, relations and images, <strong>not encrypted</strong>: import them into another space with \u201CImport a Scrivistorie package\u2026\u201D (the space's \u22EE menu). Any text editor can read the file: if the space is encrypted, keep it safe and delete it after use.
export-template = Page template
export-templates-title = Create or edit the templates, with a preview
export-templates = Templates\u2026
export-contents = Contents to export
export-contents-hint = Unticked, items of that type are not exported, together with everything they contain.
export-titles = Titles to print
export-titles-hint = For unticked types only the text is printed; two items in a row are separated by a scene break.
export-metadata = Metadata at the top (title and fields, useful for Pandoc)
import-title = Import
import-hint = A folder of Markdown files, for example an export from SiYuan, Obsidian or Tolaria. Each folder becomes an item and the files and folders inside it its children; <code>Name.md</code> next to the folder <code>Name</code> is its text.
import-pick-folder = Choose a folder\u2026
import-pick-files = or some .md files\u2026
import-untick = Untick what you do not want to import.
import-folders = Folders
import-split = Splitting the files
import-split-at = Split every file
import-split-no = No
import-split-heading = at every heading { $n }
import-split-scene = at every scene break
import-split-type = Type of the pieces
import-split-type-auto = The first child type of the files
import-split-hint = Every piece becomes a child of its file; the text before the first break stays in the file.
import-fields = Fields from the file headers
import-fields-hint = A field of the type chosen for the files receives the values converted to its kind (dates and numbers also in Italian style, choices by name); those that cannot be converted stay as text, to be fixed. \u201CNew field\u201D adds it to the type with the kind guessed from the values. Dates generated by the original program are usually not needed.
import-where = Where
import-new-space = In a new space
import-space-name = Space name
import-existing = In an existing space
import-space = Space
import-inside = Inside (optional)
import-inside-placeholder = at the top level, or search for an item\u2026
import-wrap = Create an item for the folder
import-report = What was converted
new-space-title = New space
name = Name
new-space-placeholder = For example: Novels
new-space-encrypted = Encrypted
new-space-encrypted-note = (opened with the keyring password)
comment-title = Comment
comment-text = Text
comment-placeholder = Write the comment\u2026
comment-submit = Comment

## Dettagli

det-readonly = Read only: here you are { $role ->
        [proprietario] the owner
        [editor] an editor
        [commentatore] a commenter
        [lettore] a reader
       *[other] { $role }
    }.
det-readonly-comment = Read only: here you are { $role ->
        [proprietario] the owner
        [editor] an editor
        [commentatore] a commenter
        [lettore] a reader
       *[other] { $role }
    }; you can comment.
det-image-replace = Replace\u2026
det-image-choose = Choose\u2026
det-invalid-title = The value in the file does not match the field's kind ({ $kind }): fix it here
det-proposal = Proposal
det-proposes = proposes
det-with-ai = with the AI
det-clear-field = clearing the field
det-id-title = The item's identifier: it is also the name of its file ({ $id }.json)
det-tag-remove-named = Remove the tag { $tag }
det-category-remove-named = Remove from the category { $category }
det-adopt-title = Add \u201C{ $field }\u201D to the fields of the type { $type } (as text; you can rename it later from the Types and fields menu)
det-modified = Modified { $when }
det-modified-by = by { $who }
det-link-target-named = Item to link: { $relation }
det-confirm-limits = To respect the limits of \u201C{ $relation }\u201D:
det-missing = missing
det-download-images = { $n ->
        [one] Download the external image
       *[other] Download the { $n } external images
    }
det-open-suggestions = { $n ->
        [one] 1 suggestion to decide
       *[other] { $n } suggestions to decide
    }
det-sugg-proposal = Proposal: { $action }
det-sugg-proposes = proposes to { $action }
det-sugg-accepted = Accepted
det-sugg-rejected = Rejected
det-sugg-was-proposal = proposal to { $action }
det-sugg-proposed = proposed to { $action }
det-with-ai-model = with the AI ({ $model })
det-reopen = Reopen
det-note-resolved = \u2713 { $who } marked this as resolved
det-note-reopened = \u21BA { $who } reopened this
det-note-resolved-you = \u2713 You marked this as resolved
det-note-reopened-you = \u21BA You reopened this
det-resolve = Resolve
untitled = untitled
det-in-trash = In the trash: it can be read, but it must be restored (\u22EE menu in the tree) before editing.
det-export = Export\u2026
det-graph-title = The graph of this item: what it contains and its links, including outgoing ones
det-graph = Graph
det-in-tree = In the tree
det-in-tree-title = Show where it is in the tree: opens the space and the parents and selects it
det-properties = Properties
det-type-title = Change the type: fields, relations and text stay as they were
det-custom-type-placeholder = type name, then Enter
det-date-calendar = Calendar of the date
det-date-calendar-title = Which calendar the date is written in
det-open-timeline = Open the timeline
det-image-remove = Remove
det-open-link = Open the link
det-invalid = invalid value
det-accept = Accept
det-reject = Reject
det-withdraw-title = Delete the proposal
det-withdraw = Withdraw
det-timeline = Timeline
det-copy-id = Copy the id
det-alias = Aliases
det-alias-placeholder = other names, separated by commas
det-alias-title = Names under which the item is found in the [[ menu and linked: John, Smith, Mr Smith
det-tags-title = Your tags: only you can see them
det-tags = Tags
det-tag-remove = Remove the tag
det-tag-add = add a tag
det-tag-new = New tag
det-tag-add-title = Enter to add; several tags separated by commas
det-categories = Categories
det-category-remove = Remove from the category
det-category-add = Add a category
det-category-option = \uFF0B category\u2026
det-free-fields-title = Fields the type's schema does not declare: they stay as text
det-free-fields = Other fields
det-new-field = new field
det-value = value
det-add = Add
det-stats = Text statistics
det-chars = Characters (with spaces)
det-chars-no-spaces = Characters (without spaces)
det-words = Words
det-pages = Standard pages
det-pages-title = Characters with spaces divided by characters per page (View \u2192 Characters per page\u2026)
det-signed-title = Verified signature: this person really sent it
det-unsigned-title = This version has no verified signature: it is not certain who wrote it
det-unsigned = (signature not verified)
det-history-title = Saved versions and changes over time: compare and restore
det-history = History and versions\u2026
det-move-here = Move here
det-change = Change
det-link = Link
det-new = New\u2026
det-relations = Relations
det-confirm = Confirm
det-replace = Replace
det-rel-free-title = Relation not declared in the schema
det-rel-free = free
det-broken-title = The item no longer exists
det-broken = broken reference
det-in-trash-note = in the trash
det-wrong-type-title = The relation does not expect this type
det-wrong-type = unexpected type
det-move-up = Move up
det-move-down = Move down
det-unlink = Remove the link
det-add-more = + Add to \u201C{ $rel }\u201D
det-other-relation = + Relation
det-free-relation-option = Custom name\u2026
det-relation-name-optional = relation name (empty: link)
det-relation-name-label = Relation name
det-link-search = search for the item to link\u2026
det-link-target = Item to link
det-backlinks = Backlinks
det-no-mentions = No text mentions it.
det-outline = Outline
det-no-headings = No headings in the text.
det-drag-heading = Drag to move the chapter
det-images = Images
det-image-missing = Missing image
det-download-images-title = Download the missing external images from the internet
det-comments = Comments and suggestions
det-accept-all = Accept all
det-reject-all = Reject all
det-no-comments = No comments on this document: select some text and press \u{1F4AC}.
det-detached-title = The commented paragraph was deleted or moved: the comment stays here with the quoted text
det-detached = Detached: the commented text is gone
det-open-created = Open the created item
det-reply = Reply
det-withdraw-change = Withdraw the change
det-open-dialog = Open the conversation
det-redo = Ask to redo it
det-delete = Delete
det-delete-confirm = Delete the comment and all its replies?

## Prove

words-count = { $n ->
        [one] { $n } word
       *[other] { $n } words
    }

## Barra degli strumenti

tb-toolbar = Formatting
tb-block = Paragraph type
tb-paragraph = Paragraph
tb-heading-1 = Heading 1
tb-heading-2 = Heading 2
tb-heading-3 = Heading 3
tb-undo = Undo ({ $key })
tb-redo = Redo ({ $key })
tb-bold-label = B
tb-bold = Bold ({ $key })
tb-italic-label = I
tb-italic = Italic ({ $key })
tb-underline-label = U
tb-underline = Underline ({ $key })
tb-shift = Shift+
tb-strike = Strikethrough ({ $key })
tb-highlight = Highlight
tb-code = Code ({ $key })
tb-superscript = Superscript
tb-subscript = Subscript
tb-bullet-list = Bulleted list
tb-ordered-list = Numbered list
tb-blockquote = Quote
tb-scene-break = Scene break
tb-table = Table: insert one; inside a table, rows, columns and header
tb-image = Image: choose one or more files (you can also drag or paste them into the text)
tb-link = Web link
tb-ref = Reference to another item: links the selected text, or type [[ in the text
tb-date = Story date of the paragraph: puts it on the timeline
tb-comment = Comment on the selected text
tb-ai = Quick AI actions on the selection: correct, rewrite, translate\u2026
tb-suggest = Review mode: changes become suggestions to accept or reject
tb-find = Find in document ({ $key })
tb-width = Page width (click to change it)
tb-width-current = Page width: { $width } (click to change it)
width-narrow = narrow
width-medium = medium
width-full = full (the whole pane)
theme-to-light = Switch to the light theme
theme-to-dark = Switch to the dark theme
tb-row-above = Row above
tb-row-below = Row below
tb-col-left = Column on the left
tb-col-right = Column on the right
tb-header-row = First row as header on/off
tb-delete-row = Delete the row
tb-delete-col = Delete the column
tb-delete-table = Delete the table

## Dettagli

sugg-withdrawn = Change withdrawn.
sugg-rejected = Suggestion rejected.
sugg-accepted = Suggestion accepted.
sugg-field-changed = The field has changed
sugg-field-changed-question = { $message }. Accept the proposed value anyway?
sugg-accept-anyway = Accept anyway
field-proposal-sent = Proposal sent: the author decides.
copied = Copied: { $text }
not-copied = Not copied: { $error }
field-when = When
field-when-help = The date in the story's calendar: it appears on the timeline
field-lang = Language
field-lang-help = The language of the text: it also applies to the items inside, until one sets another. Used by the spell checker and by exports
field-lang-inherit-from = Inherits: { $lang } (from \u201C{ $from }\u201D)
field-lang-inherit = Inherits: { $lang }
field-lang-none = Not set (Italian)

## Date

month-1 = January
month-2 = February
month-3 = March
month-4 = April
month-5 = May
month-6 = June
month-7 = July
month-8 = August
month-9 = September
month-10 = October
month-11 = November
month-12 = December
date-dmy = { $d } { $month } { $y }
date-my = { $month } { $y }

## Albero

tree-trash-empty-space-title = Delete forever the items that come from \u201C{ $space }\u201D
tree-trash-space-deleted-title = Deleted space: restoring an item brings the space back
tree-trash-space-title = Space these items come from
tree-expand = Expand
tree-new-inside = New item inside this
tree-more-actions = More actions
tree-trash-empty = The trash is empty.
tree-trash-expiry = Items in the trash are deleted after 30 days.
tree-trash-empty-all = Empty trash
tree-space-deleted = space deleted
tree-trash-empty-short = Empty
tree-no-items = No items yet: create one with \u201C+ New\u201D.

## Albero

nav-locked-title = Locked encrypted space: click to open it
nav-toggle-title = Open or close the space
nav-no-spaces = No spaces: create one with \u201C+ New space\u201D.
nav-locked = encrypted, locked
nav-unlocked = encrypted, open
nav-unlocked-title = Encrypted space, open
nav-new-in-space = New item in this space
nav-more-actions-space = More actions on the space
nav-trash-title = Open or close the trash: deleted items end up here

## Viste

types-type-title = Type: { $key }
types-group-by-label = Group { $plural } by
types-by = by { $field }
types-table-of = Table of { $plural }
types-no-items = No items yet.
types-group-by-title = Group by option
types-group-by = group\u2026
types-table-title = Open as a table: one column per field, with sorting and filters

## Viste

types-no-spaces = No spaces.

## Viste

search-type = Type to search.
search-none = No results for \u201C{ $query }\u201D.
search-docs = { $n ->
        [one] 1 document
       *[other] { $n } documents
    }
search-capped = : there are more, add a word to narrow down
search-other-points = { $n ->
        [one] one more place
       *[other] { $n } more places
    }
search-rest = \u2026 and { $n } more: find them in the document
search-count-title = Paragraphs where it appears

## Viste

cat-manage-title = Create, rename and move the categories
cat-manage = Manage\u2026
cat-no-tags = No tags: they are added in an item's details.

## Viste

cat-no-items = No items.

## Accesso

captcha-js = JavaScript is needed for the automatic check.

## Pagina iniziale

home-title = spaces
home-folder = Working folder:
home-trash-note = ({ $n ->
        [one] 1 item
       *[other] { $n } items
    }: they can be restored from there for 30 days)
home-app-only = On this server you do not write in the browser: you write with the <strong>Scrivistorie app</strong> on your computer, and here the texts are synchronized encrypted (the server keeps them without being able to read them). Spaces other people share with you arrive in the app.
home-step-1 = <strong>Install and open the</strong> Scrivistorie <strong>app</strong> on your computer (ask whoever invited you). Once open, the app opens the browser at the right address by itself: no need to look for it.
home-step-2-before = In the app, menu <strong>Scrivistorie \u2192 Synchronization\u2026</strong>: type the address of this server,
home-step-2-after = , and a name for the computer.
home-step-3 = This page opens with a code: log in with your account and confirm. From then on the app synchronizes, and in <strong>Synchronization\u2026</strong> you find the spaces shared with you (\u201CDownload\u201D).
home-shutdown = Quit Scrivistorie
home-account = Account
home-lead = Choose a space or create a new one.
home-change = Change\u2026
home-no-spaces = There are no spaces yet.
home-trash = \u{1F5D1} Trash
space-syncing = Synchronizing\u2026
home-sync = Synchronization\u2026
home-sync-note = to get the spaces of another device here
home-new-space-placeholder = For example: The refuge
home-account-ready = Your account is ready.
menu-account-short = My account
home-shutdown-title = Shuts down the server: to reopen Scrivistorie, start the program again

## Pagina iniziale

setup-title = choose the folder
setup-lead = Choose the folder to work in: Scrivistorie will keep your spaces there, one file per item. You can add other folders and switch between them from the <strong>File</strong> menu.
setup-no-folder = No working folder open. Start the server with <code>--data</code> and the path of a folder.

## Pagina iniziale

profile-title = my account
loading = Loading\u2026

## Accesso

login-title = log in
login-lead = Log in with your username (or email) and password.
login-user = Username or email
password = Password
login-submit = Log in
login-register = No account? Register
login-ask-invite = No account? Ask whoever runs the server for an invitation.
login-forgot = Forgot your password?
login-forgot-admin = Forgot your password? Ask an administrator for a link.
login-link-again = To link an app you always log in with your password: this way the app cannot end up on the account of whoever left the browser open.

## Accesso

register-title = registration
register-lead = We will send you an email to confirm the address.
register-approval = After the confirmation an administrator will approve the account.
password-rules = At least { $n } characters. A sentence of several words is perfect; the most common passwords are not accepted.
register-accept-1 = I have read, understand and fully accept the
register-terms = Terms and Conditions of Use
register-accept-2 = and the
register-privacy = Privacy Policy
register-required = (required)
register-clauses = Pursuant to arts. 1341 and 1342 of the Italian Civil Code, I specifically approve the clauses concerning: { $clauses }.
register-mail-service = I agree to receive technical communications about the service
register-mail-commercial = I agree to receive commercial communications
register-optional = (optional)
register-have-account = Already have an account?
register-heading = Register
register-trap = Website
email = Email
username = Username
username-title = 2 to 32 characters: letters without accents, digits, dot, hyphens
register-name-placeholder = How others will see you (optional)
password-repeat = Repeat the password
register-consents = Consents

## Accesso

forgot-title = forgotten password
forgot-heading = Forgotten password
forgot-lead = Type the account's username or email: we will send you a link to choose a new one.
forgot-submit = Send me the link
forgot-back = Back to login

## Accesso

invite-title-reset = new password
invite-title = invitation
invite-reset-lead-1 = Choose a new password for
invite-reset-lead-2 = Open sessions will be closed.
invite-lead = You have been invited. Choose a username and password: you will need them to log in.
invite-lead-admin = You have been invited as an administrator. Choose a username and password: you will need them to log in.
invite-save-password = Save the password
invite-create-account = Create the account
invite-invalid = The link is not valid or has expired. Ask whoever runs the server for a new one.
invite-go-login = Go to login
invite-name-placeholder = How others will see you
invite-email-placeholder = To log in and to recover the password

## Accesso

message-resend = It did not arrive: send the email again

## Accesso

link-title = connect the app
link-lead = Type the code you see in the Scrivistorie app (<em>Synchronization \u2192 Connect a server</em>).
link-not-you = You are not { $user }, or the app belongs to someone else?
link-heading = Connect the app
link-code = Code
link-next = Next
link-other-account = Log in with another account
link-check-code = Check that the code is the same one you see in the app:
link-note = The app will be able to synchronize your spaces with this server (always encrypted: the server does not read them). You can remove it whenever you want from the profile, in \u201CAPI keys and devices\u201D.
link-refuse = Do not connect
link-accept = Connect
link-profile = Your profile

## Accesso

legal-back = Back to registration

## Accesso

link-confirm-1 = Connect
link-confirm-2 = to your account
legal-unpublished-1 = The text has not been published yet. Whoever runs the server writes it in
legal-unpublished-2 = (Markdown) or gives its address in the configuration file.

## Tipi e campi

schema-type-locked-title = Type { $level ->
        [nucleo] of the core
       *[other] of the standard package
    }: it can be extended with your own fields
schema-rel-locked-title = Relation { $level ->
        [nucleo] of the core
       *[other] of the standard package
    }
schema-rel-context = of { $type }
schema-type-yours = your type
schema-level = { $level ->
        [nucleo] core
       *[other] standard
    }
schema-rel-yours = your relation
schema-type-uses = { $n ->
        [one] One item uses this type.
       *[other] { $n } items use this type.
    }
schema-type-locked = Type { $level ->
        [nucleo] of the core
       *[other] of the standard package
    }: the name and existing fields cannot be changed, but you can add your own fields.
schema-field-locked-title = Field { $level ->
        [nucleo] of the core
       *[other] of the standard package
    }
schema-items = { $n ->
        [one] 1 item
       *[other] { $n } items
    }
schema-options-placeholder =
    Protagonist
    Supporting
    Extra
schema-card = each links { $card }
schema-inverse-card = each is linked by { $card }
schema-symmetric-same = the same in both directions (symmetric)
schema-all-tree = (all those of the tree)
schema-add-type = Add a type
schema-add-from = Add a source type
schema-rel-locked = Relation { $level ->
        [nucleo] of the core
       *[other] of the standard package
    }: it cannot be changed.
schema-version = version { $v }
schema-none = none
schema-rejected-v = The package file (version { $v }) was rejected:
schema-rejected = The package file was rejected:
schema-in-use-v = version { $v } is in use.
schema-in-use-core = only the core is in use.
schema-fields-incl = (including those added to the core types)
schema-upload = Upload a package\u2026
schema-type-uses-title = Items of this type
schema-new-type-button = + New type
schema-tree-rel-title = Tree relation: the links are the children
schema-tree = tree
schema-new-rel-button = + New relation
schema-shared = Shared
schema-standard = Standard package
schema-warnings = Schema files not loaded:
schema-key-title = Key in the item files (it does not change if you change the name)
schema-plural = Plural
schema-has-text = Has a text
schema-archived = Archived: not offered for new items; existing ones stay.
schema-restore-type = Restore the type
schema-archive-type-title = No longer offered for new items; existing ones stay
schema-archive-type = Archive the type
schema-fields = Fields
schema-field-name = Field name
schema-title-badge-title = Works as the title in the tree and in references
schema-title-badge = title
schema-field-uses-title = Items that have a value in this field
schema-widen-title = Change the kind without losing the values
schema-restore = Restore
schema-archive-field-title = Hidden if empty; the values stay in the files
schema-archive = Archive
schema-option = Option
schema-restore-option = Restore the option
schema-archive-option = Archive the option (the values stay)
schema-new-option = new option
schema-new-option-label = New option
schema-add-field = Add a field
schema-field-placeholder = for example: Date of birth
schema-kind = Kind
schema-decimals = Decimals
schema-any = any
schema-unit = Unit
schema-unit-placeholder = for example: years
schema-options = Options, one per line
schema-help = Help (optional)
schema-help-placeholder = hint shown on the field
schema-add-field-submit = Add the field
schema-from = From
schema-to = To
schema-how = How
schema-tree-how = tree relation: the links are the children in the tree, in order
schema-how-many = How many
schema-other-side = From the other side
schema-links = Links
schema-seen-other-side = Seen from the other side
schema-ordered = In order
schema-add-to = Add a target type
schema-widen-rel-title = It can be widened, not narrowed: existing links stay valid
schema-widen-rel = Allow more links
schema-widen-inverse-title = It can be widened, not narrowed
schema-widen-inverse = Allow more links from the other side
schema-restore-rel = Restore the relation
schema-archive-rel-title = No longer offered; existing links stay
schema-archive-rel = Archive the relation
schema-rel-hint = Types are added and limits are widened; to narrow, create a new relation, so the links already written stay valid.
schema-attributes = Attributes of each link
schema-no-attributes = None. An attribute says something about the link itself: for example the role of a character in a scene.
schema-attr-placeholder = for example: Role
schema-add-attr = Add the attribute
schema-standard-hint = Types, fields and relations shared by all users, between the core and yours. A new package is accepted only if it adds: the version grows, and the types, fields, options and relations of the one in use stay (they are archived, not removed), so the data already written stays valid.
schema-download = Download the one in use
schema-upload-rejected = Package rejected, nothing has changed:
schema-new-rel = New relation
schema-new-rel-hint = A relation of yours applies to all your spaces. The link is written in the file of the source item and is also seen from the other side.
schema-rel-placeholder = for example: Mother
schema-inverse-placeholder = for example: Children
schema-symmetric = The same in both directions (for example: Spouse, Friends)
schema-from-any = From (none: any type)
schema-to-any = To (none: any type)
schema-each-links = Each links
schema-each-linked = Each is linked by
schema-create-rel = Create the relation
schema-new-type = New type
schema-new-type-hint = A type of yours applies to all your spaces. After creating it you can add fields.
schema-type-placeholder = for example: Faction
schema-plural-placeholder = for example: Factions
schema-title-field = Title field
schema-title-field-title = The field that works as the title in the tree and in references
schema-create-type = Create the type

## Frontend

you = You

## Conflitti di sincronizzazione (cs-core unione.rs, web/src/conflitti.js)
sync-conflict-mark = \u26A0 Sync conflict: the paragraph above is this computer's version, the one below the version that came from another one. Keep the right one and delete the other (and this note).

## Bookmarks (details.html)
det-bookmarks = Bookmarks
det-no-bookmarks = No bookmarks.
det-no-bookmarks-hint = No bookmarks: select a word or put the cursor somewhere, then \u{1F516} in the toolbar.
det-bookmark-point = Bookmark
det-bookmark-edit = Title and color
det-bookmark-remove = Remove the bookmark
det-bookmark-missing = missing bookmark
det-bookmark-link = Link\u2026
det-bookmark-link-title = Link the bookmark
det-bookmark-link-relation = Relation
det-bookmark-link-target = Document to link
det-bookmark-link-other = Bookmark in the other document
det-bookmark-link-none = No bookmark (the whole document)

## Spell checking (app.html)
menu-spell = Spell checking
menu-spell-title = Underline misspelled words in the document's language (LibreOffice dictionaries)
menu-dictionaries = Dictionaries\u2026
menu-languages = Languages\u2026
det-shared-with = Shared with
det-shared-space = the whole space
det-shared-doc = this document
det-shared-from = from \xAB{ $title }\xBB
det-shared-you = you
det-shared-offline = The server does not answer: who sees the whole space is not known right now.

home-lingue = Languages
home-lingue-gestisci = Manage languages\u2026
`;var Re=`# web

## Frontend

w-piccola-terzo-larghezza-testo = Small: a third of the text width
w-media-due-terzi-larghezza-testo = Medium: two thirds of the text width
w-piena-tutta-larghezza-testo = Full: the whole text width
w-immagine = Image
w-testo-alternativo = Alternative text
w-alt = Alt
w-testo-alternativo-descrive-immagine-chi = Alternative text: describes the image to those who cannot see it
w-sostituisci-altro-file = Replace with another file\u2026
w-mostra-file-cartella = Show the file in the folder
w-percorso-originale = Original path
w-scarica = Download
w-scarica-immagine-questo-indirizzo = Download the image from this address
w-scegli-file = Choose the file\u2026
w-carica-file-questa-immagine = Upload the file for this image
w-ai = , with the AI ({ $via_ai }),
w-questo-blocco-seguono = this block and the { $v0 } that follow
w-questo-blocco-quello-segue = this block and the one that follows
w-questo-blocco = this block
w-dopo = after \u201C{ $etichetta_dove }\u201D
w-piu-avanti-testo = further on in the text
w-all-inizio-testo = at the beginning of the text
w-espressione-trova-anche-testo-vuoto = the expression also finds empty text
w-espressione-non-valida = invalid expression: { $v0 }
w-sostituisci = Replace with
w-sostituisci-questo-passa-successivo-invio = Replace this one and go to the next (Enter)
w-tutti = All
w-sostituisci-tutti-ctrl-alt-invio = Replace all (Ctrl+Alt+Enter)
w-espressione-regolare = Regular expression
w-cerca-testo = Find the text
w-testo = { $v0 } of { $length }
w-cifrato-bloccato-aprilo-prima = \u2014 encrypted and locked: open it first
w-non-puoi-scriverci = \u2014 you cannot write in it
w-non-ci-sono-altri-spazi = There are no other spaces: create one from the panel.
w-sposta = Move
w-va-fondo-primo-livello-dello = It goes to the bottom of the top level of the chosen space, with all its children, comments and history;
w-immagini-usa-copiano-riferimenti-altri = the images it uses are copied. The references that other documents of this space make to it no longer
w-trovano-piu-restano-segnati-come = find it (they stay, marked as broken).
w-sposta-altro-spazio = Move to another space
w-sposta-altro-spazio-2 = Move \u201C{ $title }\u201D to another space
w-spostamento = Moving \u201C{ $title }\u201D\u2026
w-non-spostato = Not moved: { $message }
w-spostato = \u201C{ $title }\u201D moved to \u201C{ $v1 }\u201D.
w-pacchetto-contiene-tutto-spazio-non = The package contains the whole space NOT encrypted: anyone with the file can read it. Keep it safe and delete it after importing it.
w-esporta-chiaro = Export unencrypted
w-non-file-json = { $name } is not a JSON file
w-non-pacchetto-scrivistorie = { $name } is not a Scrivistorie package
w-non-importare = Do not import
w-hai-aperto-scrivistorie-pacchetto = You opened with Scrivistorie the package
w-suoi-elementi-vanno-fondo-allo = {"."} Its items go to the bottom of the chosen space.
w-importa-nello-spazio = Import into the space
w-non-c-spazio-aperto-cui = There is no open space to import it into: create one, then reopen the file.
w-importa-pacchetto = Import a package
w-non-pacchetto-scrivistorie-2 = { $nome } is not a Scrivistorie package
w-filtra-righe = Filter the rows
w-tabella-non-carica = The table does not load: { $message }
w-filtra = Filter by { $label }
w-tutti-2 = { $label }: all
w-colonne = Columns
w-testo-2 = { $length } of { $length1 }
w-ordina = Sort by { $label }
w-elemento = Item
w-ancora-nessun-elemento-tipo-questo = No items of type { $v0 } in this space yet.
w-tua = Yours
w-salvata = Saved
w-unisci-modifiche = Merge the changes{ $v0 }
w-resto-modifiche-tue-altrui-gia = The rest of the changes (yours and others') is already merged.
w-hai-eliminato-questo-blocco-ma = You deleted this block, but elsewhere it was changed.
w-hai-modificato-questo-blocco-ma = You changed this block, but elsewhere it was deleted.
w-blocco-cambiato-modo-diverso-entrambe = The block changed differently on both sides.
w-tutte-due = Both
w-segue-titolo-clic-aprire-doppio = Follows the title. Click to open, double click to edit
w-clic-aprire-doppio-clic-modificare = Click to open, double click to edit the text
w-blocco-non-supportato-questa-versione = Block \u201C{ $type }\u201D not supported by this version: it is kept as it is.
w-contenuto-non-supportato-questa-versione = Content not supported by this version
w-trascina-spostare-blocco = Drag to move the block
w-scegli-numero-tra-100-100000 = Choose a number between 100 and 100000.
w-caratteri-cartella-spazi-inclusi = Characters per page, spaces included
w-cartella-editoriale-standard-caratteri-30 = The standard editorial page is { $DEFAULT_CARTELLA } characters (30 lines of 60 characters).
w-salva = Save
w-caratteri-cartella = Characters per page
w-mostra-cartella = Show in the folder
w-esci-scrivistorie = Quit Scrivistorie
w-esci-scrivistorie-2 = \u23FB Quit Scrivistorie
w-salva-testo-sospeso-chiude-scrivistorie = Saves the pending text and closes Scrivistorie
w-verifica-automatica-corso = Automatic check in progress\u2026
w-verifica-automatica-non-riuscita-ricarica = The automatic check failed: reload the page.
w-attimo-finisce-verifica-automatica-poi = One moment: the automatic check finishes, then the form is sent by itself\u2026
w-scrivi-cercare-elemento = Type to search for an item\u2026
w-cerca-elemento-collegare = Search for the item to link\u2026
w-data-storia = Story date: { $d }
w-trascina-ridimensionare-doppio-clic-larghezza = Drag to resize, double click for the initial width
w-linea-tempo-quale-calendario-fondamentale = Timeline of which fundamental calendar
w-linea-tempo = Timeline of
w-filtra-voci = Filter the entries
w-mostra-anche-paragrafi-data = Also show paragraphs with a date
w-paragrafi = Paragraphs
w-linea-tempo-non-carica = The timeline does not load: { $message }
w-tutto-spazio = { $name } \u2014 the whole space
w-linea-parallela = Parallel line of \u201C{ $name }\u201D ({ $span })
w-nello-spazio-non-c-ancora = There is no calendar in the space yet.
w-crea-elemento-tipo-calendario-mesi = Create an item of type Calendar (with months, eras and, if needed, hours): at the top of the space it applies to everything, inside a novel or a project it applies to that. Additional calendars are created inside the fundamental calendar. Then give items a date in the \u201CWhen\u201D field, or with \u{1F4C5} in the toolbar.
w-nuovo-calendario = New calendar\u2026
w-nessuna-voce-questi-filtri = No entries with these filters.
w-ancora-nessuna-data-questa-linea = No dates on this line yet: give items a date in the \u201CWhen\u201D field, or with \u{1F4C5} in the toolbar (to a paragraph or to the whole item).
w-date-senza-posto-sulla-linea = Dates with no place on the line
w-calendari = Calendars
w-non-caricata = \u201C{ $name }\u201D not uploaded: { $msg }
w-immagine-non-scaricata = Image not downloaded: { $msg }
w-scaricamento-immagini = Downloading the images: { $v0 } of { $length }\u2026
w-caricamento-immagini = Uploading { $length } images\u2026
w-caricamento-immagini-2 = Uploading the images: { $v0 } of { $length }\u2026
w-cartella-aperta-gestore-file-non = Folder opened: the file manager does not allow selecting the file.
w-cartella-non-aperta = Folder not opened: { $message }
w-immagine-incollata-altro-spazio-non = An image pasted from another space was not copied: choose the file again.
w-salvataggio-non-riuscito = Saving failed: { $message }
w-modifiche-unite-tue-quelle-fatte = Changes merged: yours and those made elsewhere.
w-come-editor-tue-modifiche-testo = As an editor your changes to the text are always proposed to the author.
w-prima-invia-scarta-suggerimenti = First send or discard the suggestions.
w-nessuna-modifica-proporre = No changes to propose.
w-suggerimenti-non-inviati = Suggestions not sent: { $message }
w-suggerimento-inviato = Suggestion sent.
w-sistema = system
w-nome-categoria-nuova = Name of the new category
w-dentro = Inside
w-primo-livello = at the top level
w-pubblica-tutti = public (for everyone)
w-nuovo-nome = New name
w-sposta-dentro-altra-categoria = Move into another category
w-sposta-2 = Move \u201C{ $nome }\u201D up
w-giu = Down
w-sposta-giu = Move \u201C{ $nome }\u201D down
w-rinomina = Rename
w-elementi-questa-categoria = Items in this category
w-valgono-tutti-spazi-quelle-sistema = They apply to all spaces. System categories (they come with Scrivistorie) and public ones are seen by everyone and managed by an administrator. Your personal ones are seen by you and by whoever accesses your spaces, as editor, commenter or reader; only you change them. An item is put in a category from its details.

## Frontend

sugg-action-modifica = change
sugg-action-eliminazione = delete
sugg-action-inserimento = add
sugg-action-spostamento = move
sugg-action-campo = change a field
sugg-action-oggetto = create an item
sugg-head-you = \u270E You proposed{ $via } to { $action }:
sugg-head = \u270E { $who }{ $via } proposes to { $action }:
sugg-someone = Someone
sugg-move-here = \u21B3 \u201C{ $label }\u201D would go here
sugg-moved-block = the moved block
merge-intro = Some blocks were changed both by you and elsewhere. { $n ->
        [one] There is one choice to make
       *[other] There are { $n } choices to make
    }: for each point choose which version to keep, or both.
img-downloading = { $n ->
        [one] Downloading an image\u2026
       *[other] Downloading { $n } images\u2026
    }
img-download-failed = { $ok ->
        [0] {""}
       *[other] Downloaded { $ok }; {""}
    }not downloaded { $n }: { $list }
img-downloaded = { $n ->
        [one] Image downloaded.
       *[other] Downloaded { $n } images.
    }
cat-delete-confirm = Delete the category \u201C{ $nome }\u201D{ $n ->
        [0] {""}
        [one] {" "}and the one inside
       *[other] {" "}and the { $n } inside
    }? The items stay, just without this category.
ref-edit = Edit the reference
ref-linked-to = Linked to
ref-follow-title = Follow the item's title
ref-unlink-title = The text stays, the link does not
ref-unlink = Remove the link
ref-apply = Apply

## Frontend (main.js)

w-modifiche-salvare = changes to save
w-suggerimenti-inviare = suggestions to send
w-modificato-altrove = changed elsewhere
w-app-non-risponde = The app does not respond.
w-app-non-collegata-server-collegala = The app is not connected to a server: connect it from \u201CSynchronization\u2026\u201D.
w-server-raggiungibile-sincronizzazione-corso = Server { $server } reachable: synchronization in progress.
w-server-non-risponde-riprovo-solo = The server { $server } does not answer. I retry by myself every { $v1 } minutes.
w-sessione-non-piu-valida-apri = The session is no longer valid: open again the address with ?token=\u2026 that the server prints at startup, then reload.
w-sessione-non-piu-valida-riapri = Session no longer valid: reopen the address with the token printed by the server.
w-server-non-risponde-ancora-esecuzione = The server does not answer: is it still running?
w-chiudi-pannello = Close the pane
w-dialogo-ai = Conversation with the AI \u2014 { $spaceName }
w-dialogo = Conversation
w-grafo-relazioni = Relations graph \u2014 { $spaceName }
w-grafo = Graph \xB7 { $v0 }
w-grafo-spazio = Graph \xB7 space
w-ai-chiama-questo-blocco = The AI calls this block { $label }
w-blocco-paragrafo-titolo-cambio-scena = A block is a paragraph, a heading, a scene break or a whole list
w-questo-elemento-non-ha-testo = This item has no text. Fields and relations are in the details column.
w-questo-testo-stato-modificato-altrove = This text was changed elsewhere while you were writing: your latest changes are not saved yet.
w-questo-testo-stato-modificato-altrove-2 = This text was changed elsewhere while you were writing.
w-unisci-modifiche-2 = Merge the changes\u2026
w-tuo-testo-stato-copiato-negli = Your text was copied to the clipboard.
w-copia-mio-testo = Copy my text
w-scarta-mie-carica-versione-salvata = Discard mine and load the saved version
w-sei-editor-modifiche-fai-testo = You are an editor: the changes you make to the text become proposals for the author, who accepts or rejects them.
w-modalita-revisione-modifiche-testo-spostamenti = Review mode: changes to the text, moves and fields in the details become suggestions, to accept or reject.
w-invia-suggerimenti = Send the suggestions
w-scarta = Discard
w-esci-dalla-modalita-revisione = Leave review mode
w-questo-elemento-stato-spostato-cestino = This item was moved to the trash or deleted.
w-errore-caricamento = Error while loading.
w-riprova = Try again
w-questo-elemento-cestino-modificarlo-ripristinalo = This item is in the trash: to edit it, restore it from the \u22EE menu in the left column.
w-sola-lettura-qui-sei-commentatore = Read only: here you are a commenter. Select the text and press \u{1F4AC} to comment, or \u270E to propose changes.
w-sola-lettura-qui-sei-lettore = Read only: here you are a reader.
w-spazio-cifrato-bloccato-sue-schede = An encrypted space was locked: its tabs are closed.
w-ai-non-disponibile = The AI is not available.
w-prima-configura-servizio-ai-impostazioni = First configure a service: AI \u2192 AI settings.
w-autori-vedono-nei-documenti-puoi = Authors are shown in the documents you can edit.
w-dialogo-questa-proposta-non-c = The conversation of this proposal no longer exists.
w-elemento-nuovo = for the new item
w-sul-blocco-comincia = on the block that starts with \u201C{ $inizio }{ $v1 }\u201D
w-rifai-proposta-partendo-dal-testo = Redo the proposal { $dove } in \u201C{ $title }\u201D, starting from the current text:
w-suggerimento-accettato-unito-testo-attuale = Suggestion accepted and merged with the current text.
w-blocco-suggerimento-non-c-piu = The block of the suggestion no longer exists: you can only reject it.
w-eliminare-blocco = Delete the block?
w-blocco-cambiato-dopo-proposta-eliminarlo = The block changed after the proposal to delete it. Delete it anyway?
w-elimina-comunque = Delete anyway
w-suggerimento = suggestion by { $autore_nome }
w-suggerimento-2 = The suggestion
w-testo-attuale = The current text
w-trascina-ridimensionare = Drag to resize
w-questo-riferimento-punta-qualcosa-non = This reference points to something that no longer exists.
w-div-class-empty-state-nessun = No active document.
w-div-class-empty-state-dialogo = Conversation with the AI. The text it reads is the one shown above the message field: \u201C\uFF0B Open text\u201D adds the one of the last pane used.
w-div-class-empty-state-tabella = Table: choose a row to see its details here; double click to open the item.
w-div-class-empty-state-linea = Timeline: choose an entry to see its details here; double click to open the text.
w-div-class-empty-state-grafo = Relations graph: choose an item to see its details here; double click to open it.
w-creazione-non-riuscita = Creation failed: { $message }
w-spazio-cifrato-bloccato-aprilo-prima = The space is encrypted and locked: open it first.
w-non-caricata-2 = \u201C{ $name }\u201D not uploaded: { $v1 }
w-scegli-scrivi-tipo = Choose or type a type.
w-qui-non-c-ancora-calendario = There is no calendar here yet: create one (New \u2192 Calendar) in the space or in the project.
w-calendario = Calendar
w-data = Date of
w-questo-paragrafo = this paragraph
w-tutto = the whole { $title }
w-togli-data = Remove the date
w-data-storia-2 = Story date
w-calendario-2 = Calendar
w-data-2 = Date
w-nome-mese-se-c-dell = With the name of the month and, if there is one, of the era; the time at the end (\u201Core 18\u201D). It appears on the timeline.
w-apri-prima-documento = Open a document first.
w-seleziona-prima-pezzo-testo = Select a piece of text first.
w-nessun-elemento-trovato = No item found
w-scegli-dall-elenco-elemento-collegare = Choose the item to link from the list.
w-tipi-non-disponibili = Types not available: { $message }
w-modelli-non-disponibili = Templates not available: { $message }
w-composizione-pdf = Composing the PDFs\u2026
w-composizione-pdf-2 = Composing the PDF\u2026
w-esportazione = Exporting\u2026
w-esportato = Exported
w-scegli-prima-elemento-tutto-spazio = Choose an item first; for the whole space there is \u201CSpace graph\u201D.
w-apri-prima-spazio = Open a space first.
w-apri-prima-documento-2 = Open the document first.
w-scrivistorie-non-spento = Scrivistorie not shut down: { $message }
w-spazi-cifrati-bloccati = Encrypted spaces locked.

## Frontend (main.js)

block-pos = Block { $n } of { $total }
block-pos-ai = Block { $n } of { $total } \xB7 for the AI { $label }
review-pending = Review mode: { $n ->
        [one] 1 change to propose
       *[other] { $n } changes to propose
    }.
import-unconverted = ; { $count } { $n ->
        [one] unconverted value stays
       *[other] unconverted values stay
    } as text, to be fixed

## Frontend (main.js)

import-images = , { $count } { $n ->
        [one] image
       *[other] images
    }
import-missing = {" "}({ $count } missing)
import-done = Imported { $count } items{ $extra }.

## Frontend (menu e dialoghi)

w-appunti-non-sono-disponibili = the clipboard is not available
w-copia-percorso-cartella = Copy the folder path
w-copia-percorso-file = Copy the file path
w-condividi = Share\u2026
w-persone = People\u2026
w-esporta-spazio-non-cifrato = Export the space (unencrypted)\u2026
w-ai-questo-spazio = The AI in this space\u2026
w-elimina-spazio = Delete space\u2026
w-elimina-definitivamente = Delete permanently\u2026
w-salva-versione = Save a version\u2026
w-sposta-altro-spazio-3 = Move to another space\u2026
w-sposta-cestino = Move to the trash
w-percorso-non-copiato = Path not copied: { $message }
w-nuovo-titolo = New title
w-ai-puo-lavorare-questo-spazio = The AI can work in this space.
w-ai-non-lavora-piu-questo = The AI no longer works in this space.
w-blocca-spazio = Lock the space
w-password-dello-spazio = Space password\u2026
w-togli-cifratura = Remove the encryption\u2026
w-apri-spazio = Open the space\u2026
w-cifra-spazio = Encrypt the space\u2026
w-nuovo-nome-dello-spazio = New name of the space
w-eliminare-spazio-tutto-suo-contenuto = Delete the space \u201C{ $name }\u201D? All its content goes to the trash, from where it can be restored for 30 days: restoring an item brings the space back.
w-elimina-spazio-2 = Delete space
w-eliminazione-dello-spazio-contenuto-va = Deleting the space \u201C{ $name }\u201D: the content goes to the trash\u2026
w-spazio-non-eliminato = Space not deleted: { $message }
w-non-rinominato = Not renamed: { $message }
w-spostamento-cestino = Moving \u201C{ $title }\u201D to the trash\u2026
w-spostato-cestino-puo-ripristinare-30 = \u201C{ $title }\u201D{ $more } moved to the trash. It can be restored for 30 days.
w-non-spostato-cestino = Not moved to the trash: { $message }
w-ripristino = Restoring \u201C{ $title }\u201D\u2026
w-ripristinato = \u201C{ $title }\u201D restored in \u201C{ $where }\u201D.
w-ripristinato-spazio-cui-veniva-tornato = \u201C{ $title }\u201D restored: the space it came from is back.
w-non-ripristinato = Not restored: { $message }
w-eliminare-sempre-tutto-quello-contiene = Delete \u201C{ $title }\u201D and everything it contains forever? It can no longer be recovered.
w-elimina-sempre = Delete forever
w-eliminazione = Deleting \u201C{ $title }\u201D\u2026
w-non-eliminato = Not deleted: { $message }
w-eliminare-sempre-elementi-cestino-vengono = Delete forever the items in the trash that come from \u201C{ $label }\u201D?
w-svuotare-cestino-tutti-elementi-suo = Empty the trash? All the items in it will be deleted forever.
w-svuotamento-cestino = Emptying the trash\u2026
w-cestino-non-svuotato = Trash not emptied: { $message }
w-forze = Forces
w-cerchi-concentrici = Concentric circles
w-cerchio = Circle
w-nessun-collegamento-mostrare-questi-filtri = No links to show with these filters.
w-disposizione = Layout
w-trova-elemento = Find an item
w-mostra-anche-collegamenti-dell-albero = Also show the tree links (book \u2192 chapters\u2026)
w-senza-collegamenti = Without links
w-mostra-anche-elementi-non-hanno = Also show the items that have no links
w-mostra-tutto-grafo = Show the whole graph
w-adatta = Fit
w-questo-elemento-non-c-piu = This item no longer exists: choose another item, or the space graph from the space's \u22EE menu.
w-torna-grafo-prima = Back to the previous graph
w-indietro = Back
w-tutto-spazio-2 = The whole space
w-gruppo = Group of
w-clic-dettagli-doppio-clic-apri = Click: details \xB7 double click: open \xB7 right click: switch to that item's group
w-mostra-questo-tipo = Show this type
w-nascondi-questo-tipo = Hide this type
w-caricamento-non-riuscito = Upload failed: { $message }
w-crea-elemento-importa-tutto-dentro = Create an item \u201C{ $title }\u201D and import everything inside it
w-si-no = yes/no
w-cosa-diventa = What { $name } becomes
w-campo-libero-com = free field, as it is
w-non-importare-2 = do not import
w-scrivi-nome-nuovo-spazio = Type the name of the new space.
w-importazione-non-riuscita = Import failed: { $message }
w-non-esiste-ancora-verra-creata = does not exist yet: it will be created
w-cartella-scrivistorie = Scrivistorie folder
w-non-cartella = it is not a folder
w-usa-comunque = Use anyway
w-usa-questa-cartella = Use this folder
w-percorso-cartella = Folder path
w-cartella-superiore = Parent folder
w-sottocartelle = Subfolders
w-nome-cartella-nuova = name of the new folder
w-nome-cartella-nuova-2 = Name of the new folder
w-sfoglia-sistema = Browse with the system\u2026
w-oppure-crea-dentro = or create inside:
w-questa-cartella = This folder: { $v0 }.
w-nessuna-sottocartella = No subfolders.
w-cartella-non-esiste-ancora-verra = The folder does not exist yet: it will be created.
w-usa-cartella = Use the folder \u201C{ $name }\u201D
w-se-non-esiste-viene-creata = { $suggested } \u2014 if it does not exist it is created
w-scegli-altra-cartella = Choose another folder
w-cartelle-non-disponibili = Folders not available: { $message }
w-apri = Open
w-toglie-cartella-questo-elenco-file = Removes the folder from this list: the files stay where they are
w-non-trovata = not found
w-cartelle-lavoro = Working folders
w-ogni-cartella-ha-suoi-spazi = Each folder has its own spaces. Here you switch from one folder to another, or add a new one.
w-server-stato-avviato-data-cambiare = The server was started with --data: to change folder, start it without.
w-aggiungi-altra-cartella = Add another folder\u2026
w-apri-questa-cartella = Open this folder
w-spegnere-scrivistorie-testo-sospeso-viene = Shut down Scrivistorie? The pending text is saved first. To reopen it, start the program again.
w-spegni = Shut down
w-scrivistorie-spento-puoi-chiudere-questa = Scrivistorie is shut down. You can close this tab.
w-riaprirlo-lancia-nuovo-programma-riapre = To reopen it, start the program again: it reopens on the last working folder.

## Importazione

imp-items = { $n ->
        [one] 1 item
       *[other] { $count } items
    }
imp-words = { $n ->
        [one] 1 word
       *[other] { $count } words
    }
imp-files = { $n ->
        [one] 1 file
       *[other] { $count } files
    }
imp-folders = { $n ->
        [one] 1 folder
       *[other] { $count } folders
    }
imp-images = { $n ->
        [one] 1 image
       *[other] { $count } images
    }
imp-links = { $n ->
        [one] 1 link
       *[other] { $count } links
    }
imp-links-unresolved = { $n ->
        [one] 1 [[\u2026]] link
       *[other] { $count } [[\u2026]] links
    }
imp-found = { $n ->
        [one] 1 found
       *[other] { $count } found
    }
imp-missing-files = { $n ->
        [one] 1 missing file
       *[other] { $count } missing files
    }
imp-web-addresses = { $n ->
        [one] 1 web address
       *[other] { $count } web addresses
    }
imp-tables = { $n ->
        [one] 1 table imported
       *[other] { $count } tables imported
    }
imp-code-blocks = { $n ->
        [one] 1 code block
       *[other] { $count } code blocks
    }
imp-fences = { $n ->
        [one] 1 unpaired "\`\`\`" line or empty block removed
       *[other] { $count } unpaired "\`\`\`" lines or empty blocks removed
    }
imp-indented = { $n ->
        [one] 1 group of indented lines treated
       *[other] { $count } groups of indented lines treated
    }
imp-html = { $n ->
        [one] 1 HTML block reduced
       *[other] { $count } HTML blocks reduced
    }
imp-skipped = { $n ->
        [one] 1 file ignored
       *[other] { $count } files ignored
    }
imp-reading = Reading { $files } Markdown\u2026
imp-uploading = Uploading: { $done } of { $files } Markdown\u2026
imp-analysing = Analysing { $files }: converting texts and structure\u2026
imp-uploading-images = Uploading the images: { $done } of { $images }\u2026
imp-from = From
imp-summary = : { $files } and { $folders }, { $items } to create.
imp-r-links = { $what } between files turned into references
imp-r-links-unresolved = { $what } without a target, left as text
imp-r-found = { $what } and to copy into the space
imp-r-missing = { $what } in the chosen folder (placeholders to replace will remain)
imp-r-remote = { $what } (placeholders: they are downloaded from the details panel of each text, with \u201CDownload the external images\u201D)
imp-r-code = { $what } in paragraphs with code format
imp-r-fences = { $what }: the text after does not become code
imp-r-indented = { $what } as text, not as code
imp-r-html = { $what } to text
imp-r-skipped = { $what } (not Markdown)
imp-importing = Importing { $items }\u2026

## Frontend (modelli, cronologia, git)

w-modello-nuovo = New template
w-modello-nuovo-parte-come-copia = The new template starts as a copy of the open one.
w-modelli = Templates
w-sorgente-typst-modello = Typst source of the template
w-documento-d-esempio = the sample document
w-documento-attivo = the active document
w-anteprima = Preview
w-duplica = Duplicate\u2026
w-caratteri = Fonts\u2026
w-vai-riga = Go to line { $n }
w-modifiche-non-salvate = Unsaved changes.
w-fornito-app = supplied with the app
w-fornito-app-modificato = Supplied with the app, changed
w-fornito-app-2 = Supplied with the app
w-modifiche-modello-non-sono-salvate = The changes to the template are not saved. Discard them?
w-lascia-modifiche = Discard the changes
w-composizione = Composing\u2026
w-prime-pagine = The first { $length } pages of { $total }.
w-dai-nome-modello = Give the template a name.
w-salvato-ma-non-compone-correggi = Saved, but it does not compose: fix the errors before exporting.
w-salvato = Saved.
w-mio-modello = My template
w-togliere-dalla-cartella-caratteri-modelli = Remove \u201C{ $name }\u201D from the fonts folder? Templates that use it will fall back to another font.
w-nessun-carattere-aggiunto-modelli-usano = No fonts added: templates use the built-in ones and the system ones.
w-caratteri-modelli = Template fonts
w-modelli-possono-usare-caratteri-incorporati = Templates can use the built-in fonts (Libertinus Serif, New Computer Modern, DejaVu Sans Mono), those installed on the computer and those added here (TTF, OTF), which stay in the templates folder. In a template:
w-aggiunti = Added
w-aggiungi-carattere = Add a font\u2026
w-tutte-famiglie-disponibili = All the available families
w-rimettere-com-era-quando-arrivato = Put \u201C{ $name }\u201D back as it was when it came with the app? The changes are lost (to keep them, first \u201CDuplicate\u2026\u201D).
w-ripristinato-2 = Restored.
w-eliminare-modello-file-cancella-dalla = Delete the template \u201C{ $name }\u201D? The file is deleted from the templates folder.
w-modelli-impaginazione = Page layout templates
w-modelli-decidono-aspetto-pdf-pagina = Templates decide how the PDF looks: page, fonts, title page, headings, scene break. They are Typst files: a template defines
w-guida-typst = Typst guide
w-descrizione = Description
w-anteprima-2 = Preview with
w-testo-3 = in \u201C{ $sezione }\u201D
w-esportato-qualche-avviso = Exported, with some warnings
w-stampa-conviene-ogni-immagine-arrivi = For print every image should reach at least 300 dpi at the chosen size: with \u201CSize\u201D in the editor (a third, two thirds, the full width) you make it smaller, or you replace it with a larger file.
w-ho-capito = Got it
w-perm-esporta = can export, copy and duplicate
w-perm-esporta-nota = Without \u201Ccan export, copy and duplicate\u201D the recipient's app does not export, copy, duplicate, move to other spaces or pass to the AI, and keeps its copy encrypted on disk (screenshots and copying by hand remain possible).
w-copia-non-permessa = Whoever shared this with you does not allow copying this text.
w-accesso-tolto-titolo = Access removed
w-accesso-tolto-da = { $owner } removed your access to \u201C{ $name }\u201D.
w-accesso-tolto = Your access to \u201C{ $name }\u201D was removed.
w-accesso-tolto-copia-eliminata = The copy on this computer has been deleted.
w-accesso-tolto-copia-resta = The copy on this computer stays, but it no longer syncs.
w-testo-iniziale = Initial text
w-modifiche = Changes
w-modifiche-giorno = The day's changes
w-versione = Version
w-prima-ripristino = Before a restore
w-modifica-esterna = External change
w-1-blocco-uguale = \u2026 1 identical block \u2026
w-nessuna-differenza-testo-attuale = No differences from the current text.
w-esempio-prima-stesura = For example: First draft
w-nota-facoltativa = Note (optional)
w-nome-versione = Version name
w-nota = Note
w-salva-versione-2 = Save the version
w-versione-salvata-trovi-cronologia-versioni = Version \u201C{ $name }\u201D saved. You find it in History and versions.
w-salva-versione-3 = Save a version of \u201C{ $title }\u201D
w-testo-adesso-resta-conservato-questo = The current text is kept with this name; you keep writing on the same document.
w-scegli-versione-sinistra-confrontarla-testo = Choose a version on the left to compare it with the current text.
w-testo-attuale-2 = Current text
w-nasce-revisione-quando-cambiano-almeno = A revision is created when at least { $threshold } words change, and one per day.
w-versioni-salvate = Saved versions
w-ancora-nessuna-versione-revisioni-nascono = No versions yet: revisions are created with substantial changes, once a day, or with \u201CSave a version\u201D.
w-testo-4 = from { $da }
w-firmata = signed by { $nome } \u2713
w-firma-non-verificata = \u26A0 signature not verified
w-carico = Loading\u2026
w-confronta-testo-attuale = Compare with the current text
w-leggi-questa-versione = Read this version
w-ripristina-questo-testo = Restore this text\u2026
w-rinomina-2 = Rename\u2026
w-elimina-versione = Delete the version\u2026
w-testo-attuale-sara-sostituito-questo = The current text will be replaced by this one. It stays in the history (\u201CBefore a restore\u201D), so you can go back. Fields and links do not change.
w-testo-ripristinato-testo-prima-cronologia = Text restored. The previous text is in the history.
w-testo-ripristinato = Text restored.
w-versione-sparisce-dalla-cronologia-testo = The version \u201C{ $name }\u201D disappears from the history; the current text does not change.
w-versione-eliminata = Version deleted.
w-cronologia = History of \u201C{ $title }\u201D
w-controllo-git = Checking git\u2026
w-home-anna-documenti-archivio-storie = /home/anna/Documents/story-archive
w-https-github-com-anna-storie = https://github.com/anna/stories.git (optional)
w-tuo-nome-utente-sul-servizio = your username on the service
w-token-accesso-personale = personal access token
w-accesso-remoto-utente-token = Access to the remote (user and token)
w-indirizzo-https-chiede-accesso-posto = For an https:// address that asks for access. Instead of the password you need a personal access token with write permission: on GitLab \u201CPreferences \u2192 Access tokens\u201D with \u201Cwrite_repository\u201D, on GitHub \u201CSettings \u2192 Developer settings \u2192 Personal access tokens\u201D with \u201CContents: read and write\u201D. For a git@\u2026 address the computer's SSH key applies (without a passphrase, or with ssh-agent).
w-token = Token
w-ricorda-token-questo-computer-cartella = Remember the token on this computer (in the data folder, readable only by you)
w-cartella-https-git = a folder, or https://\u2026 / git@\u2026
w-spazi-ci-sono-gia-questo = The spaces that are already on this computer are replaced with those of the archive: the changes made here after the export are lost. To work on several computers together there is synchronization.
w-salvato-lascialo-vuoto-usarlo = saved: leave it empty to use it
w-niente-nuovo-registrare-archivio-era = Nothing new to record: the archive was already up to date.
w-uniti-commit-remoto-aveva-piu = Merged the commits the remote had in addition.
w-inviato-remoto = Pushed to the remote.
w-lettura = Reading\u2026
w-spazio-cifrato = Encrypted space
w-c-gia-sostituisce = already exists{ $v0 }: it is replaced
w-scegli-almeno-spazio = Choose at least one space.
w-sostituisci-importa = Replace and import
w-importazione = Importing\u2026
w-file-tipi-campi = { $tipi } files of types and fields
w-portachiavi-apre-sua-password = the keyring (it opens with its password)
w-archivio-importato = Archive imported.
w-archivio-git = Git archive
w-tutti-spazi-repository-git-testi = All spaces in a git repository: the texts in Markdown to read anywhere, the history in the commits (with who wrote and when), and in the _scrivistorie folder the spaces as the app saves them (with history, comments and images) to reopen them on another computer. Encrypted spaces stay encrypted. git must be installed on the computer; for the remote, user and token below (or the credentials already configured in git).
w-cartella-repository = Repository folder
w-repository-remoto = Remote repository
w-invia-remoto-dopo-esportazione = Push to the remote after the export
w-git-non-installato-scaricalo-git = git is not installed: download it from git-scm.com, then reopen this dialog.

## Frontend (modelli, cronologia, git)

git-replace-confirm = { $n ->
        [one] One space is already
       *[other] { $n } spaces are already
    } on this computer: importing them replaces them with the archive's version. Continue?

## Frontend (cifratura e sincronizzazione)

w-fatto = Done
w-tua-chiave-recupero = Your recovery key
w-se-dimentichi-password-portachiavi-solo = If you forget the keyring password, only this key opens your encrypted spaces. Nobody, not even us, can recover them without it.
w-copiata = Copied
w-copia = Copy
w-stampa = Print\u2026
w-stampala-scrivila-carta-tienila-lontano = Print it or write it on paper and keep it away from the computer. It is shown only once.
w-ho-messa-sicuro = I have put it in a safe place
w-portachiavi-spazi-cifrati = A keyring for the encrypted spaces
w-password-portachiavi-almeno-caratteri-frase = Keyring password (at least { $min_password } characters: a sentence is perfect)
w-crea-portachiavi = Create the keyring
w-spazi-cifrati-aprono-portachiavi-protetto = Encrypted spaces open with the keyring, protected by a password. The password is needed once per session; after 10 minutes without using an encrypted space, it locks by itself.
w-password-non-puo-recuperare-dopo = The password cannot be recovered: afterwards we will give you a recovery key to print.
w-portachiavi-dell-account = The keyring of the account
w-password-quella-scelta-quando-creato = on { $server }: the password is the one chosen when it was created (also on another computer).
w-portachiavi-questa-app-non-collegata = The keyring of this app (not connected to a server): the password is the one chosen when it was created.
w-apri-portachiavi = Open the keyring
w-password-portachiavi = Keyring password
w-password-dimenticata-usa-chiave-recupero = Forgot the password? Use the recovery key.
w-chiave-recupero = Recovery key
w-chiave-recupero-13-gruppi-4 = The recovery key (13 groups of 4 characters)
w-password-nuova-portachiavi = New keyring password
w-ripeti-password-nuova = Repeat the new password
w-apri-cambia-password = Open and change the password
w-apri-spazio-sua-password = Open the space with its password
w-password-dello-spazio-2 = Space password
w-questo-spazio-non-tuo-portachiavi = This space is not in your keyring: maybe it comes from another computer.
w-aperto-sua-password-entra-tuo = Opened with its password, it enters your keyring: next times that will be enough.
w-cifra-spazio-2 = Encrypt the space
w-serve-portachiavi-aperto = The keyring must be open.
w-documenti-cronologia-immagini-nome-dello = Documents, history, images, the space name and what it has in the trash are rewritten encrypted. From now on the space opens with the keyring.
w-copie-chiaro-esistono-gia-altrove = The unencrypted copies that already exist elsewhere stay: backups, the system trash, old versions on a network disk. If they matter, delete them yourself.
w-negli-spazi-cifrati-ai-ora = For now the AI does not work in encrypted spaces.
w-togli-cifratura-2 = Remove the encryption from \u201C{ $name }\u201D
w-riscrivi-chiaro = Rewrite unencrypted
w-tutto-spazio-viene-riscritto-chiaro = The whole space is rewritten unencrypted on the disk: anyone with access to the computer will be able to read it.
w-password = Password of \u201C{ $name }\u201D
w-password-dello-spazio-lasciala-vuota = Space password (leave it empty to remove it)
w-piu-portachiavi-aprire-questo-spazio = In addition to the keyring: to open this space on a computer that does not have your keyring.
w-portachiavi = Keyring
w-non-hai-ancora-portachiavi-nasce = You do not have a keyring yet: it is created when you create the first encrypted space (New space \u2192 \u201CEncrypted\u201D).
w-aperto-spazi-cifrati-bloccano-dopo = Open. Encrypted spaces lock after { $blocco_minuti } minutes without activity.
w-chiuso = Closed.
w-impronta-tua-chiave-condivisione = Fingerprint of your key for sharing:
w-cambia-password-portachiavi = Change the keyring password
w-password-attuale = Current password
w-password-nuova = New password
w-cambia-password = Change the password\u2026
w-chiave-recupero-nuova = A new recovery key
w-chiave-recupero-prima-smettera-valere = The previous recovery key will stop working.
w-chiave-recupero-nuova-2 = New recovery key\u2026
w-blocca-tutto = Lock everything
w-sincronizzazione = Synchronization
w-collegamento-stato-rifiutato-dal-server = The connection was refused by the server.
w-codice-scaduto-vale-dieci-minuti = The code has expired (it lasts ten minutes): try again.
w-collegamento-non-riuscito = The connection failed.
w-server-sincronizzazione-tuoi-spazi-passano = With a sync server your spaces go from one computer to another, always encrypted: the server only keeps envelopes it cannot open.
w-indirizzo-server = Server address
w-nome-questo-computer = Name of this device
w-vedrai-sul-server-confermare-profilo = You will see it on the server, to confirm, and in the profile, where you can disconnect it.
w-conferma-collegamento-pagina-server-aperta = Confirm the connection in the server page that opened in the browser. Check that the code is this one:
w-aprila-qui = Open it from here
w-attesa-conferma = Waiting for confirmation\u2026
w-controllo-server = Checking the server\u2026
w-collegata = Connected to
w-come = as
w-allinea-portachiavi = Align the keyring
w-prova = Test
w-scollegare-app-file-sul-computer = Disconnect the app from { $server }? The files on the computer stay where they are.
w-scollega = Disconnect
w-stato-sincronizzato = synchronized
w-stato-errore = error
w-scaricamento-in-corso = Downloading\u2026
w-corso = in progress\u2026
w-server-non-raggiungibile-riprova-solo = server not reachable: it retries by itself every two minutes (or right away with \u201CLook for the server\u201D in the Scrivistorie menu)
w-cifrato-chiuso-sincronizza-quando-apri = encrypted and closed: it synchronizes when you open it
w-serve-portachiavi = the keyring is needed
w-non-piu-sul-server-te = no longer on the server for you: the copy here stays
w-puo-modificare = can edit
w-puo-commentare = can comment
w-puo-leggere = can read
w-carico-spazi = Loading the spaces\u2026
w-spazio-nome-cifrato-vedi-portachiavi = A space (the name is encrypted: you see it with the keyring open)
w-sul-server-non-questo-computer = on the server, not on this computer
w-attesa = waiting
w-conflitti-cerca-conflitto-testo = { $conflitti } conflicts: search for \u201C\u26A0 Conflict\u201D in the text
w-solo-questo-computer = only on this computer
w-uscire-non-riceverai-piu-modifiche = Leave \u201C{ $name }\u201D? You will no longer receive the changes and you will no longer be able to send any; the copy on this computer stays.
w-esci-dallo-spazio = Leave the space
w-controllo-sicurezza = \u26A0 Security check
w-server-ha-mandato-qualcosa-non = : the server sent something that does not match the space register. The suspicious changes were not applied; if it happens again, the server could be tampered with.
w-ho-visto = Seen
w-modifiche-attesa-conferma-dal-registro = { $in_attesa } changes waiting for confirmation from the register
w-non-sincronizzare = Do not synchronize
w-smettere-sincronizzare-spazio-resta-questo = Stop synchronizing \u201C{ $name }\u201D? The space stays on this computer. It can also be removed from the server: the other computers that synchronize it will stop receiving it.
w-solo-qui = Only here
w-togli-anche-dal-server = Remove from the server too
w-sincronizza = Synchronize
w-chiave-firma-cambiata = Signing key changed
w-cio-queste-persone-mandano-chiave = : what these people send with the new key shows as \u201Cnot verified\u201D until you accept it. If they did not redo their keyring, someone could be impersonating them: compare the new fingerprint by voice before accepting it.
w-prima = (before
w-accetta-chiave-nuova = Accept the new key
w-firma-proprietario-da-confermare = Compare with { $who } (in person, by phone) the fingerprint of their signing key. The app uses this key to decide whether a new space key really comes from { $who }: until you have compared it, a hostile server could have given one of its own.
w-ho-confrontato-impronta-firma = I compared the fingerprint
w-firma-proprietario-verificata = { $who }'s signature compared \u2713
w-firma-proprietario-non-verificata = { $who }'s signature to compare
w-proprietario-nuovo = The server says the space now belongs to { $who } (before: { $before }). If { $before } really handed it over, compare with { $who } (in person, by phone) the fingerprint of their signature, then accept. If not, the server is cheating: leave it as it is.
w-accetta-proprietario = I compared the fingerprint: accept the new owner
w-sul-server-tutto-viaggia-cifrato = On the server everything travels encrypted, even the spaces that are unencrypted here. Changes leave by themselves a few seconds later; without a network they wait.
w-sincronizza-ora = Synchronize now
w-password-portachiavi-server = Password of the server's keyring
w-chiave-recupero-portachiavi-server = Recovery key of the server's keyring
w-password-nuova-vale-portachiavi-tutti = The new password applies to the keyring on all computers: the others will receive it from the server.
w-non-ricordo-password-uso-chiave = I do not remember the password: I use the recovery key
w-ricordo-password = I remember the password
w-questo-computer-c-portachiavi-diverso = On this computer there is a keyring different from the one kept on the server (for example, created separately on two computers). To synchronize the encrypted spaces the same keyring is needed: this computer can switch to the server's. The spaces here stay openable: they receive the slot of the new keyring.
w-usa-portachiavi-server = Use the server's keyring
w-spazi-cifrati-non-hanno-ricevuto = { $length } encrypted spaces did not receive the slot: open them and try again.
w-togliere-non-ricevera-piu-niente = Remove { $username } from \u201C{ $name }\u201D? They will no longer receive anything. The space takes a new key and everything is sent again encrypted with it (it takes a moment); the copy { $username } already has on their computer stays theirs.
w-spazio-ha-password-sua-scrivila = The space has its own password: type it to keep it with the new key (empty: the password is removed, you put it back later)
w-carico-persone = Loading the people\u2026
w-puo = Can
w-condividi-2 = Share
w-spazio-resta-cifrato-sua-chiave = The space stays encrypted: its key reaches only the chosen person, closed with their public key.
w-prima-volta-app-ricorda-quella = The first time the app remembers that key; if one day it changes, it warns and does not share until you accept it.
w-essere-sicuri-nessuno-sia-messo = To be sure nobody got in between, compare the fingerprint by voice.
w-aggiungi-persona = Add a person
w-persone-2 = People of \u201C{ $name }\u201D
w-chiave-cambiata-se-non-ha = { $username }'s key has changed. If they did not create a new keyring, someone could be impersonating them.
w-prima-2 = Before:
w-adesso = Now:
w-ho-confrontato-impronta-accetta-chiave = I compared the fingerprint: accept the new key
w-fatto-spazio-non-ha-piu = Done. The space no longer has its own password: you put it back with \u201CSpace password\u2026\u201D.
w-chiave-verificata-primo-uso = \u2713 key verified on first use
w-chiave-mai-vista-questo-computer = key never seen on this computer
w-nessuna-chiave-pubblica-sul-server = no public key on the server
w-persone-3 = People
w-condiviso-impronta-sua-chiave-ricordata = Shared with { $username }. Fingerprint of their key, remembered from now on: { $impronta }
w-condiviso = Shared with { $username }.
w-prima-adesso = { $message }. Before: { $v1 } \xB7 now: { $v2 }
w-condividere-spazio-app-dev-essere = To share a space the app must be connected to a Scrivistorie server: the space travels there, encrypted, and reaches only the people you choose.
w-collega-server = Connect to a server\u2026
w-non-sincronizza-ancora-condividerlo-va = \u201C{ $name }\u201D is not synchronized yet. To share it, it must first go to the server (encrypted, like everything that goes there).
w-sincronizza-condividi = Synchronize and share

## Frontend (cifratura e sincronizzazione)

sync-code-valid = { $server } \xB7 the code is still valid for { $n ->
        [one] 1 minute
       *[other] { $n } minutes
    }. Did the page not open?
sync-server-ok = The server answers. Synchronized spaces: { $spazi }. Used { $used }.
sync-server-ok-quota = The server answers. Synchronized spaces: { $spazi }. Used { $used } of { $quota }.
sync-device-keyring = \u201C{ $device }\u201D, since { $date }. The connection key is in the system keyring.
sync-device-file = \u201C{ $device }\u201D, since { $date }. The connection key is in a file only you can read (there is no system keyring).
sync-shared-by = shared by { $who } \xB7 { $role }
sync-other-person = another person
crypt-print-title = Recovery key
crypt-print-heading = keyring recovery key
crypt-print-note = It opens the encrypted spaces if you forget the password. Keep it in a safe place, away from the computer.
crypt-printed-on = Printed on { $date }

## Frontend (account e persone)

w-copiato = Copied
w-testo-5 = { $browser } on { $os }
w-nome-come-ti-vedono-altri = Name (how others see you)
w-salva-nome = Save the name
w-salvato-2 = Saved
w-senza-mail-entri-solo-nome = Without an email you log in only with the username; it will be needed to recover the password.
w-mail-confermata = Email confirmed.
w-mail-non-ancora-confermata-conferma = Email not confirmed yet: the confirmation will arrive by email.
w-mail-anche-entrare = Email (also to log in)
w-salva-mail = Save the email
w-clausole-approvate-parte-artt-1341 = Clauses approved separately (arts. 1341-1342 of the Italian Civil Code)
w-comunicazioni-tecniche = Technical communications
w-comunicazioni-commerciali = Commercial communications
w-ricevo-comunicazioni-commerciali = I receive commercial communications
w-nessun-consenso-registrato-account-creato = No consent recorded (account created with an invitation).
w-password-nuova-almeno-caratteri-frase = New password (at least { $min } characters; a sentence is perfect)
w-cambia-password-2 = Change the password
w-due-password-nuove-non-coincidono = The two new passwords do not match.
w-password-cambiata-altre-sessioni-sono = Password changed: the other sessions have been closed.
w-scollegare-app-quel-computer-smettera = Disconnect \u201C{ $name }\u201D? The app on that computer will stop synchronizing until you connect it again.
w-revoca = Revoke
w-questa = \xB7 this one
w-esci-tutti-altri-dispositivi = Log out from all the other devices
w-sei-ultimo-amministratore-server-prima = You are the last administrator of the server: before deleting the account make someone else an administrator (Users\u2026).
w-non-hai-spazi-tuoi = You have no spaces of your own.
w-tuoi-commenti-tue-proposte-negli = Your comments and proposals in other people's spaces stay, with author \u201Cdeleted account\u201D.
w-hai-giorni-ripensarci-entrando-password = You have { $giorni } days to think again: logging in with the password (or from the link in the email) cancels it. Then everything is deleted and the email and username are free again.
w-scarica-prima-tuoi-dati = Download your data first
w-tua-password = Your password
w-confermare-scrivi-tuo-nome-utente = To confirm, type your username, \u201C{ $username }\u201D
w-elimina-mio-account = Delete my account
w-lascia-stare = Never mind
w-account-eliminazione = Account being deleted
w-tuo-account-sara-eliminato-tuoi = Your account will be deleted on { $data }, with your spaces. Until then you can cancel by logging in with the password or from the link we sent you by email.
w-sessioni-aperte = Open sessions
w-browser-dispositivi-cui-sei-entrato = The browsers and devices you logged in from. If you see one you do not know, log it out and change the password.
w-chiavi-api-dispositivi = API keys and devices
w-computer-app-collegata-collegano-sincronizzazione = The computers with the app connected (\u{1F4BB}: they connect from \u201CSynchronization\u201D in the app, with a code to confirm here). They are valid until you disconnect them.
w-archivio-zip-tuoi-spazi-formato = A zip archive with your spaces (in Scrivistorie's file format, which the app on the computer opens), your document types and the account data: consents, sessions, log.
w-scarica-miei-dati = Download my data
w-elimina-account-tuoi-spazi-hai = Delete the account and your spaces. You have 30 days to think again.
w-riattiva = Reactivate
w-disattiva = Disable
w-link-scegliere-password-nuova-mandare = A link to choose a new password, to send to whoever forgot it
w-nuova-password = New password\u2026
w-link-password-nuova-valido-giorni = Link for a new password for { $username }, valid { $expires_days } days:
w-elimina-ora-account-spazi-senza = Delete the account and its spaces now, without waiting (at the person's request)
w-eliminare-subito-account-suoi-spazi = Delete the account \u201C{ $username }\u201D and its spaces right away? There is no going back.
w-elimina-subito = Delete now
w-utente-elimina = Delete\u2026
w-utente-elimina-titolo = Delete the account with all its data: spaces, sessions, linked computers, email. Username and email become free again
w-eliminare-account-tutti-dati = Delete the account \u201C{ $username }\u201D with all its data (spaces, also on the sync server, linked computers, email)? Username and email become free again and the person can start over. There is no going back.
w-account-eliminato-spazi = Account \u201C{ $username }\u201D deleted ({ $spazi } spaces).
w-sara-eliminato = { $username } \xB7 will be deleted on { $v1 }
w-approva = Approve
w-toglie-iscrizione-mail-nome-utente = Removes the registration: email and username are free again
w-approvare = to approve
w-mail-confermare = email to confirm
w-gestisce-utenti-pacchetto-standard-non = Manages users and the standard package (it does not see other people's spaces for this)
w-inviti-non-ancora-usati = Invitations not used yet: { $pending_invites }.
w-iscrizioni-attesa = Pending registrations
w-account-eliminazione-2 = Accounts being deleted
w-hanno-chiesto-essere-eliminati-loro = They asked to be deleted: their spaces are not visible; when the 30 days are over they are deleted by themselves.
w-solo-invito = Invitation only
w-entra-solo-invito-amministratore = You join only with an administrator's invitation.
w-iscrizione-libera = Open registration
w-chiunque-iscrive-dalla-pagina-d = Anyone registers from the login page, confirming the email.
w-iscrizione-approvazione = Registration with approval
w-chiunque-iscrive-conferma-mail-poi = Anyone registers and confirms the email; then an administrator approves.
w-come-entra-questo-server = How to join this server
w-modalita-fissata-file-configurazione-server = The mode is set in the server configuration file ([iscrizioni] modalita): it is changed there.
w-server-non-spedisce-mail-manca = The server does not send emails ([mail] is missing in the configuration file): without email confirmation you can register only with an invitation.
w-iscrizione-chiede-accettare-termini-informativa = Registration asks to accept the terms and the privacy notice given in the server file.
w-solo-mail = Only emails from: { $v0 }.
w-mail-facoltativa-invito-parte-se = email (optional: the invitation sends itself)
w-crea-invito = Create an invitation
w-amministratore = for an administrator
w-invito-mandato-valido-giorni-link = Invitation{ $who } sent to { $sent_to }, valid { $expires_days } days. The link, if needed:
w-invito-valido-giorni-mandalo-chi = Invitation{ $who }, valid { $expires_days } days: send it to whoever must join.
w-utenti = Users
w-iscrizioni = Registrations
w-chi-disattivato-non-entra-piu = Whoever is disabled can no longer log in, but their spaces stay. \u201CDelete\u2026\u201D instead removes the account with all its data: username and email become free again, to start over.
w-inviti = Invitations
w-come-amministratore = as an administrator
w-proprietario = Owner
## Frontend (account e persone)

ppl-unknown-program = unknown program
ppl-consent-denied = denied
ppl-consent-given = given
ppl-consent-accepted = accepted
ppl-consent-text = text
ppl-consent-line = { $name }: { $what } on { $date }
ppl-key-connected = connected on { $date }
ppl-key-created = created on { $date }
ppl-key-used = used on { $date }
ppl-key-never = never used
ppl-spaces-deleted = { $n ->
        [one] Your space on the sync server will be deleted.
       *[other] Your { $n } spaces on the sync server will be deleted.
    } The copies on your computer stay.
ppl-lose-access = { $n ->
        [one] One person who received them loses access.
       *[other] { $n } people who received them lose access.
    }
## Frontend (AI)

w-non-usare-piu-ai-qui = Stop using the AI here
w-usa-ai-questo-spazio = Use the AI in this space
w-ai-spazio-cifrato = The AI in an encrypted space
w-questo-spazio-cifrato-usi-ai = In this encrypted space you use the AI. Conversations are saved encrypted, like the documents.
w-questo-spazio-cifrato-se-usi = This space is encrypted. If you use the AI here, the text it reads (documents, selection, space instructions) goes to the service or program you chose:
w-servizio-online-openrouter-simili-riceve = an online service (OpenRouter and similar) receives it in clear, like any text you send it;
w-agente-come-claude-code-codex = an agent like Claude Code or Codex receives it in clear and can keep a copy in its folders;
w-modello-sul-tuo-computer-ollama = a model on your computer (Ollama) does not send it out.
w-dialoghi-dell-ai-questo-spazio = The AI conversations of this space are saved encrypted, like the documents. The choice applies only on this computer and is changed from the space's \u22EE menu (\u201CThe AI in this space\u2026\u201D).
w-solo-contesto = only the context
w-anche-collegati = also the linked ones
w-anche-stesso-genitore = also the same parent
w-tutto-spazio-4 = the whole space
w-tutti-spazi = all spaces
w-vai-blocco-testo = Go to block { $breve } in the text
w-risposta-non-riuscita = The answer failed
w-risposta-fermata = Answer stopped.
w-risposta-interrotta-programma-fermato-mentre = Answer interrupted: the program stopped while answering.
w-risposta-stata-troncata-ha-raggiunto = The answer was truncated: it reached the maximum number of tokens.
w-modello-ha-rifiutato-rispondere = The model refused to answer.
w-m = \${ $v0 } / \${ $v1 } per M
w-servizio = Service
w-cerca-modello = search for a model\u2026
w-modello = Model
w-provider = Provider
w-non-configurato = { $cur } (not configured)
w-titolo-dialogo = Conversation title
w-token-costo-dialogo = Tokens and cost of the conversation
w-scrivi-all-ai-invio-mandare = Write to the AI\u2026 (Enter to send, Shift+Enter for a new line)
w-ai-puo = The AI can:
w-osservazioni-punti-precisi-diventano-commenti = Remarks on precise points become comments in the text
w-riscritture-diventano-proposte-accettare-rifiutare = Rewrites become proposals to accept or reject
w-subito-annulla-dialogo = Right away, with \u201CUndo\u201D in the conversation
w-quali-altri-documenti-ai-puo = Which other documents the AI can read by itself, with your permissions
w-invia = Send
w-aggiungi-contesto-testo-aperto-nell = Add the text open in the last pane used to the context
w-aggiungi-contesto-selezione-testo = Add the selection in the text to the context
w-selezione = \uFF0B Selection
w-aggiungi-contesto-documenti-dentro-testo = Add the documents inside the open text to the context (for example the scenes of a chapter)
w-aggiungi-contesto-documenti-collegati-testo = Add the documents linked to the open text to the context (relations and references)
w-collegati = \uFF0B Linked
w-questo-dialogo-non-c-piu = This conversation no longer exists.
w-dialogo-non-apre = The conversation does not open: { $message }
w-annulla-dalla-cronologia-documento = \xB7 it is undone from the document's history
w-decidere-testo-campo-cambiato = { $conflitti } to decide one by one: the text or the field changed
w-gia-decise-non-permesse = { $altri } already decided or not allowed
w-accetta-tutte = Accept all
w-rifiuta-tutte = Reject all
w-risposta-fermata-raggiunto-limite = Answer stopped: the limit was reached ({ $quale }).
w-ragionamento = Reasoning
w-sta-fermando = is stopping\u2026
w-scrivi-domanda-qui-sotto-testo = Write a question below. With \u201C\uFF0B Open text\u201D the AI also reads the text you are working on.
w-selezione-2 = \u2702 selection in { $t }
w-collegati-2 = \u{1F517} linked to { $t }
w-togli-dal-contesto = Remove from the context
w-apri-prima-testo-questo-spazio = First open a text of this space in a pane.
w-seleziona-prima-pezzo-testo-pannello = First select a piece of text in a pane.
w-token-inviare = \u2248 { $totale } tokens to send
w-dialoghi-ai = Conversations with the AI
w-dialoghi-sono-tuoi-altri-non = Conversations are yours: others do not see them and they do not travel with the space.
w-nessun-dialogo-questo-spazio = No conversations in this space.
w-elimina-dialogo = Delete the conversation
w-elimina-davvero = Really delete
w-messaggi = \xB7 { $messaggi } messages \xB7 { $when }
w-manca-indirizzo = The address of \u201C{ $v0 }\u201D is missing.
w-manca-comando = The command of \u201C{ $nome }\u201D is missing.
w-azione-rapida-non-ha-nome = A quick action has no name.
w-manca-istruzione = The instruction of \u201C{ $nome }\u201D is missing.
w-due-azioni-chiamano = Two actions are called /{ $id }.
w-chiave-salvata-scrivine-nuova-sostituirla = key saved \u2014 type a new one to replace it
w-incolla-chiave-se-servizio-chiede = paste the key, if the service asks for it
w-salvata-portachiavi = saved in the keyring
w-esempio-openrouter-ollama-llama-cpp = for example OpenRouter, Ollama, llama.cpp
w-indirizzo-base = Base address
w-salva-chiave = Save the key
w-provo = Testing\u2026
w-non-riesco-collegarmi = I cannot connect: { $message }
w-prova-connessione = Test the connection
w-rimuovi = Remove
w-nessun-servizio-aggiungine-serve-suo = No services. Add one: its base address is needed and, if it asks for it, the key.
w-non-trova-path-installalo-indica = \u201C{ $comando }\u201D is not in the PATH: install it, or give the full path.
w-usa-scrivistorie = Use in Scrivistorie
w-agente = Agent
w-comando = Command
w-controlla-quando-salvi = It is checked when you save.
w-argomenti = Arguments
w-esempio-acp = for example --acp
w-proposta-accettare = Proposal to accept
w-applica-subito-se-puoi-modificare = Apply right away (if you can edit the text)
w-nuovo-documento-figlio = New child document
w-commenti-testo = Comments in the text
w-solo-risposta-dialogo = Only an answer in the conversation
w-azione-nuova = New action
w-istruzione = Instruction
w-segnaposto-testo-selezionato-documento-risposta = Placeholders: {"{"}selezione{"}"} (the selected text), {"{"}titolo{"}"} (of the document), {"{"}richiesta{"}"} (the answer to the question, or the rest after /name). The selection and its blocks arrive in the context anyway.
w-risultato = Result
w-domanda-prima-partire = Question before starting
w-facoltativa-esempio-lingua = optional, for example \u201CIn which language?\u201D
w-motore = Engine
w-menu = In the \u2728 menu
w-servizi-compatibili-openai-chat-completions = OpenAI-compatible services (Chat Completions): OpenRouter, Ollama, llama.cpp, LM Studio, OpenAI, Mistral\u2026 The keys go in the system keyring, not in the configuration file.
w-aggiungi-servizio = \uFF0B Add a service
w-agenti-parlano-acp-tuo-accesso = Agents that speak ACP, with your access: Claude Code (claude-agent-acp), Codex (codex-acp), Gemini CLI, OpenCode, Goose\u2026 They start in an empty folder and receive only the Scrivistorie tools; to any other request (files, terminal, web) Scrivistorie says no. It is a limitation, not an isolation: an agent could still use its own tools without asking.
w-aggiungi-altro-agente = \uFF0B Add another agent
w-motore-modello-predefiniti = Default engine and model
w-usano-quando-crei-dialogo-ogni = They are used when you create a conversation; in each conversation you can change them from the header. The provider is chosen when the service lists more than one (OpenRouter).
w-azioni-rapide = Quick actions
w-menu-selezione-come-nome-dialogo = In the \u2728 menu of the selection and as /name in the conversation. Each opens a conversation with its instruction. The result here is the one of /name; in the \u2728 menu it is chosen each time.
w-aggiungi-azione = \uFF0B Add an action
w-ripristina-quelle-predefinite = Restore the default ones
w-limiti = Limits
w-spesa-conta-solo-costi-servizi = Spending counts only the costs the services declare, in their currency; local services usually do not declare any.
w-giri-strumenti-risposta = Tool rounds per answer
w-durata-massima-risposta-secondi = Maximum duration of an answer (seconds)
w-spesa-massima-risposta = Maximum spending per answer
w-spesa-massima-dialogo = Maximum spending per conversation
w-spesa-massima-giorno = Maximum spending per day
w-proposte-accettare = Proposals to accept
w-testo-nuovo-posto-selezione = New text instead of the selection
w-risposta-dialogo = Answer in the conversation
w-risultato-2 = The result
w-non-hai-permesso = You do not have permission
w-vai = Go
w-nessuna-azione-rapida-aggiungile-nelle = No quick actions: add them in the AI settings.
w-azioni-rapide-dell-ai = Quick AI actions
w-sulla-selezione = \u2728 On the selection
w-consumi-dell-ai = AI usage
w-risposta = per answer { $spesa }
w-dialogo-2 = per conversation { $spesa_dialogo }
w-giorno = per day { $spesa_giorno }
w-tue-chiamate-token-costi-come = Your calls, with tokens and costs as the services declare them (those that do not declare the cost stay \u201Cno cost\u201D).
w-limiti-spesa = Spending limits: { $v0 }.
w-nessun-limite-spesa-impostano-nelle = No spending limits: they are set in the AI settings.
w-ancora-nessuna-chiamata = No calls yet.
w-spazio = By space
w-chiamate = Calls
w-token-out = Tokens (in / out)
w-costo = Cost
w-giorno-2 = By day
w-giorno-3 = Day
w-ultime-chiamate = Latest calls
w-esito = Outcome
w-istruzioni-ai = Instructions for the AI
w-esempio-romanzo-terza-persona-passato = For example: \u201CNovel in the third person, in the past tense. Italian without anglicisms. The characters' names are not changed.\u201D
w-istruzioni-ai-2 = Instructions for the AI \xB7 { $v0 }
w-valgono-tutti-dialoghi-azioni-rapide = They apply to all conversations and quick actions in this space, by anyone. They travel with the space.
w-scrive-proprietario-dello-spazio-valgono = The owner of the space writes them; they apply to all conversations in this space.
w-istruzioni-salvate = Instructions saved.

## Frontend (AI)

ai-card-applied = \u2713 { $n ->
        [one] 1 change applied
       *[other] { $n } changes applied
    } to \u201C{ $title }\u201D
ai-text = text
ai-n-proposals = { $n ->
        [one] 1 proposal
       *[other] { $n } proposals
    }
ai-n-comments = { $n ->
        [one] 1 comment
       *[other] { $n } comments
    }
ai-n-accepted = { $n } accepted
ai-n-rejected = { $n } rejected
ai-card-on = { $icon } { $what } on \u201C{ $title }\u201D

## Frontend (menu e dialoghi)

rm-imported = Imported { $n ->
        [one] 1 item
       *[other] { $n } items
    }.
rm-space-deleted = Space \u201C{ $name }\u201D deleted: { $n ->
        [one] 1 item moved
       *[other] { $n } items moved
    } to the trash.
rm-with-children = {" "}with { $n ->
        [one] 1 child
       *[other] { $n } children
    }
rm-deleted = Deleted { $n ->
        [one] 1 item
       *[other] { $n } items
    }.

## Frontend

w-disponibile = available { $v0 }%
w-agente-2 = { $v0 } \xB7 agent
w-qualsiasi-provider = Any provider ({ $length })
w-leggere = read
w-testo-aperto = \uFF0B Open text
w-figli = \uFF0B Children
w-dentro-2 = \u{1F4C1} inside { $t }
w-impostazioni-dell-ai = AI settings
w-servizio-senza-nome = unnamed service
w-servizio-compatibile-openai = OpenAI-compatible service
w-chiave = Key ({ $keyStatus })
w-trovato = Found: { $found }
w-quello-predefinito = the default one
w-servizi-via-api = Services via API
w-agenti-cli = CLI agents
w-impostazioni-dell-ai-salvate = AI settings saved.
w-errore = error { $status }
w-leggi-archivio = Read the archive
w-cartella-indirizzo-dell-archivio = Folder or address of the archive
w-verifica-automatica-fatta = \u2713 Automatic check done
w-torna = Back to { $DEFAULT_CARTELLA }
w-sposta-dentro = Move \u201C{ $nome }\u201D inside
w-sposta-3 = move\u2026
w-cifra = Encrypt \u201C{ $name }\u201D
w-maiuscole-accenti-contano-alt-c = Case and accents matter (Alt+C)
w-parola-intera-alt-w = Whole word (Alt+W)
w-espressione-regolare-alt-r = Regular expression (Alt+R)
w-sostituisci-ctrl-h = Replace (Ctrl+H)
w-precedente-maiusc-invio = Previous (Shift+Enter)
w-successivo-invio = Next (Enter)
w-chiudi-esc = Close (Esc)
w-1-sostituito = 1 replaced
w-contiene-altri-file = contains other files
w-crea-usala = Create \u201C{ $name }\u201D and use it
w-togli-dall-elenco = Remove from the list
w-configurazione = Configuration: { $config }
w-scrivistorie-spento = Scrivistorie \u2014 shut down
w-trova = find\u2026
w-blocchi-uguali = \u2026 { $equal } identical blocks \u2026
w-parole-cambiate = { $changed } words changed
w-parole = { $words } words
w-mostra-anche-blocchi-uguali = also show identical blocks
w-versione-eliminata-2 = Version \u201C{ $name }\u201D deleted.
w-versione-salvata = Version \u201C{ $name }\u201D saved.
w-descrivi-immagine-testo-alternativo = Describe the image (alternative text)
w-testo-lungo = long text
w-scelta-multipla = multiple choice
w-indirizzo-web = web address
w-campo-nuovo = \u2192 new field \u201C{ $name }\u201D ({ $v1 })
w-caricamento = loading\u2026
w-salvataggio = saving\u2026
w-errore-2 = Error { $status }
w-pacchetto-standard-versione = Standard package: version { $version }
w-tabella = Table \xB7 { $v0 }
w-sul-campo = on the field \u201C{ $campo }\u201D
w-creato = Created { $type }: { $title }
w-3-brumaio-312-brumaio-312 = 3 Brumaire 312, Brumaire 312 or 312
w-elemento-2 = the item
w-niente = (nothing)
w-applica-unione = Apply the merge
w-tieni = Keep: { $v0 }
w-documento-dell-anteprima = Preview document
w-ripristina-originale = Restore the original
w-nuovo-modello = + New template\u2026
w-fornito-modificato = supplied, changed
w-pagina = Page { $length }
w-1-pagina = 1 page.
w-pagine = { $total } pages.
w-copia-2 = { $name } (copy)
w-famiglie-disponibili = Available families ({ $length }): { $v1 }.
w-pagina-2 = on page { $v0 }
w-alle-pagine = on pages { $v0 }
w-esportato-ma-controlla = Exported, but check
w-entrato = logged in { $v0 }
w-ultimo-uso = last use { $v0 }
w-elimina-account = Delete the account\u2026
w-elimina-account-2 = Delete the account
w-senza-mail = no email
w-ultimo-accesso = last login { $v0 }
w-mai-entrato = never logged in
w-amministratore-2 = administrator
w-condividi-3 = Share \u201C{ $title }\u201D
w-crea = Create \u201C{ $v0 }\u201D
w-nuovo = new { $label }
w-percorso-copiato = Path copied: { $path }
w-spazio-eliminato = Space \u201C{ $name }\u201D deleted.
w-scaricamento-dell-immagine = Downloading the image\u2026
w-caricamento-dell-immagine = Uploading the image\u2026
w-suggerimenti-inviati = { $length } suggestions sent.
w-storie-esempio-it = stories.example.com
w-togli-accesso = Remove access
w-nome-utente-mail-sul-server = Username (or email) on the server
w-condividi-4 = Share \u201C{ $name }\u201D
w-filtra-2 = filter\u2026
w-senza-valore = { $label }: no value
w-voci = { $length } entries
w-finisce = \u201C{ $name }\u201D ends
w-paragrafo = { $type_label } \xB7 paragraph
w-senza-valore-2 = no value

## Frontend

ai-card-created = \u{1F4C4} { $n ->
        [one] 1 new document
       *[other] { $n } new documents
    } inside \u201C{ $title }\u201D
ai-connected = Connected: { $n } models available.
ai-connected-examples = Connected: { $n } models available (for example { $examples }).
ppl-username = Username: { $username }
ppl-username-admin = Username: { $username } \xB7 administrator
rm-trash-emptied = Trash emptied: { $n ->
        [one] 1 item deleted
       *[other] { $n } items deleted
    }.
pages-with-chars = Pages ({ $n } characters)

## Frontend

ai-engine-not-found = { $name } (not found)
ai-engine-no-key = { $name } (key missing)
ai-can-comment = comment on the text
ai-can-propose = propose changes
ai-can-label = assign tags and categories
git-commits = { $n ->
        [one] 1 new commit
       *[other] { $n } new commits
    }.
git-commits-history = { $n ->
        [one] 1 new commit
       *[other] { $n } new commits
    }, { $rev } of them from the history.
git-spaces = { $n ->
        [one] 1 space
       *[other] { $n } spaces
    }.
git-spaces-encrypted = { $n ->
        [one] 1 space
       *[other] { $n } spaces
    } (the encrypted ones stay encrypted).
git-imported = { $n ->
        [one] 1 space imported
       *[other] { $n } spaces imported
    }
git-imported-replaced = { $n ->
        [one] 1 space imported
       *[other] { $n } spaces imported
    } ({ $replaced } replaced)
graph-linked-outside = { $n ->
        [one] 1 linked outside
       *[other] { $n } linked outside
    }
tab-table = Table
sugg-accepted-n = { $n ->
        [one] 1 suggestion accepted
       *[other] { $n } suggestions accepted
    }.
sugg-accepted-n-left = { $n ->
        [one] 1 suggestion accepted
       *[other] { $n } suggestions accepted
    }; { $left } to merge one by one (the text changed).
sugg-rejected-n = { $n ->
        [one] 1 suggestion rejected
       *[other] { $n } suggestions rejected
    }.
tpl-family-name = Family name
ppl-email-unconfirmed = { $email } (not confirmed)

## Frontend (main.js)

import-fields-created = , { $count } new { $n ->
        [one] field
       *[other] fields
    } in the schema

## Duplicate, copy and paste (copia.js)
copy-duplicate = Duplicate
copy-copy = Copy
copy-paste-inside = Paste \u201C{ $title }\u201D inside this
copy-paste-after = Paste \u201C{ $title }\u201D after this
copy-paste-here = Paste \u201C{ $title }\u201D here
copy-ask-duplicate = \u201C{ $title }\u201D contains other items. Duplicate everything it contains too?
copy-ask-copy = \u201C{ $title }\u201D contains other items. Copy everything it contains too?
copy-only-item = Only this item
copy-whole-tree = With all its contents
copy-copied = Copied \u201C{ $title }\u201D: paste it from the \u22EE menu of an item or a space.
copy-copied-tree = Copied \u201C{ $title }\u201D with all its contents: paste it from the \u22EE menu of an item or a space.
copy-busy = Copying \u201C{ $title }\u201D\u2026
copy-failed = Copy failed: { $message }
copy-done = { $n ->
        [one] Copied \u201C{ $title }\u201D.
       *[other] Copied \u201C{ $title }\u201D ({ $n } items).
    }
copy-done-space = { $n ->
        [one] Copied \u201C{ $title }\u201D to \u201C{ $space }\u201D.
       *[other] Copied \u201C{ $title }\u201D to \u201C{ $space }\u201D ({ $n } items).
    }

## Conflitti di sincronizzazione nel testo (conflitti.js)
conflict-local = This computer
conflict-remote = From another computer
conflict-keep-local = Keep this computer's version
conflict-keep-remote = Keep the incoming version
conflict-keep-both = Keep both
conflict-resolved = Conflict resolved.

## Bookmarks (segnalibri.js)
tb-bookmark = Bookmark: on the selected word or at the cursor
bm-new = New bookmark
bm-edit = Bookmark
bm-title = Title
bm-title-placeholder = optional
bm-color = Color
bm-point-hint = At the cursor position.
bm-add = Add
bm-save = Save
bm-added = Bookmark added: it's in the right-hand column.
bm-readonly = This text is read-only: no bookmarks.
bm-in-review = Bookmarks can't be added in review mode: leave review first.
bm-select-text = Select a word, or just leave the cursor at the spot.
bm-color-giallo = yellow
bm-color-verde = green
bm-color-azzurro = blue
bm-color-viola = purple
bm-color-rosa = pink
bm-color-arancio = orange

## Spell checking (correttore.js)
spell-loading = Suggestions\u2026
spell-no-suggestions = No suggestions
spell-add = Add \u201C{ $word }\u201D to the dictionary
spell-added = \u201C{ $word }\u201D added to your dictionary.
spell-ignore = Ignore
spell-dictionaries = Dictionaries\u2026
spell-on = Spell checking on.
spell-off = Spell checking off.
spell-missing = No dictionary for { $lang }: words are not checked.
spell-dictionaries-title = Dictionaries
spell-dictionaries-intro = LibreOffice dictionaries: download the ones for the languages you write in. Dictionaries already installed on the system are used too.
spell-dictionaries-where = Dictionaries folder: { $dir }
spell-dict-installed = downloaded
spell-dict-system = system
spell-dict-download = Download
spell-dict-downloading = Downloading\u2026
spell-dict-remove = Remove
spell-dict-done = Dictionary downloaded: { $name }.
spell-words-title = Your words
spell-words-none = No words added: add them with a right click on an underlined word.
spell-word-remove = Remove from the dictionary
spell-close = Close

# Shared documents (phase 10.8b)
docshare-shared-by = documents shared by { $who } \xB7 { $role }
docshare-needs-link = To share a document the app must be linked to a Scrivistorie server: the document travels there, encrypted, and reaches only the people you choose.
docshare-intro = The person receives this document with everything it contains (also what you add later) and its comments, not the rest of the space. The role applies to this document: you can give the same person different roles on different documents.
docshare-note = The document stays encrypted: the person only receives the keys of these documents, locked with their public key. If you remove it, what you write afterwards has new keys.
docshare-perm-note = Permissions apply to all the documents of this space shared with the person.
docshare-nobody = This document is not shared with anyone.
docshare-remove-confirm = Remove \xAB{ $title }\xBB from { $username }? They will no longer receive changes; the copy on their computer stays.
docshare-from = from \xAB{ $title }\xBB
docshare-not-yours = These documents are shared with you: only whoever shared them can share them with other people.
sync-unlinked-copy = on the server it belongs to { $who }, who shares it with you, but this copy is not linked (does it come from another folder or account?): to receive it, download it in an instance with its own working folder

w-perm-condivide = can share with others
w-perm-condivide-nota = With \u201Ccan share\u201D the recipient can ask to share these documents with other people, with at most their own role and permissions: your app does the sharing on its next sync (only it has the keys).
docshare-ask-intro = { $owner } shared these documents with you. You can ask to share them with other people, with at most your role ({ $role }): { $owner }'s app does the sharing on its next sync, because only it has the keys. Until then the request waits.
docshare-ask-button = Ask to share
docshare-ask-sent = Request sent: { $username } will receive the document when { $owner }'s app syncs.
docshare-ask-pending = Pending requests
docshare-ask-done = Applied requests
docshare-ask-none = No pending requests.
docshare-ask-withdraw = Withdraw
docshare-esito-ok = shared
docshare-esito-ok_senza_permessi = shared, but without the permissions asked: the person already has other documents of this space, and they would apply to those too; the owner can give them
docshare-esito-ruolo = not done: role higher than yours
docshare-esito-non_condiviso = not done: the document is no longer shared with you
docshare-esito-permesso = not done: you do not have the export permission
docshare-esito-sconosciuto = not done: person not found
docshare-esito-vede_spazio = not needed: they already see the whole space
docshare-esito-senza_chiave = not done: the person has not linked the app yet
docshare-esito-chiave_diversa = not done: the person's key you see is not the one the owner sees (compare fingerprints)
docshare-esito-chiave_cambiata = not done: for the owner the person's key has changed

w-cedi-spazio = Hand over the space\u2026
w-cedi-spazio-domanda = Hand \u201C{ $name }\u201D over to { $username }? It becomes theirs when they accept from their app: from then on the space counts towards their server space and only they choose who joins. What do you become? If you leave, the copy on this computer is deleted once they accept.
w-cedi-resto-editor = I stay and edit
w-cedi-resto-lettore = I stay and read
w-cedi-esco = I leave the space
w-cedi-in-attesa = Waiting for { $username } to accept the space. Then you: { $resta }.
w-cedi-resta-editor = stay and edit
w-cedi-resta-commentatore = stay and comment
w-cedi-resta-lettore = stay and read
w-cedi-resta-esce = leave (the space gets a new key and, once they accept, the copy on your computer is deleted)
w-cedi-ritira = Withdraw the offer
w-cessione-per-te = { $who } is handing \u201C{ $name }\u201D over to you: accepting makes you its owner.
w-cessione-accetta = Accept the space
w-cessione-rifiuta = Decline
w-cessione-scarica = { $who } is handing this space over to you: download it, then accept it here.

docshare-give = Hand over the document\u2026
docshare-give-question = Hand \u201C{ $title }\u201D over to { $username }? They will move it into a space of theirs, with what it contains and the comments, and it will leave this space: whoever received it from you will no longer have it ({ $username } can share it again). You will receive it again from { $username }. With which role?
docshare-give-pending = Waiting for { $username } to accept the document. Then you: { $resta }.
docshare-give-done = { $username } accepted: on the next sync the document leaves this space and comes back to you shared by { $username }.
docshare-offer-for-you = { $who } is handing \u201C{ $title }\u201D over to you: you move it into a space of yours, and { $who } will receive it from you ({ $role }).
docshare-offer-a-doc = a document
docshare-offer-where = Where:
docshare-offer-no-space = First sync a space of yours to put it in.
w-cessione-accetta-doc = Take the document

# Offers for whoever uses the app: shared or handed-over spaces and documents (offerte.js, 1 December 2026).
offer-section = Shares and handovers for you
offer-title-share = A space shared with you
offer-title-docs = Documents shared with you
offer-title-handover = A space handed over to you
offer-title-doc = A document handed over to you
offer-share = { $who } shared \u201C{ $name }\u201D with you ({ $role }). Download it to this computer?
offer-docs = { $who } shared some documents with you ({ $role }). Download them to this computer?
offer-unnamed = a space
offer-later = Later
offer-open-sync = Choose where to put it\u2026
offer-download-accept = Download and accept
offer-refuse-confirm = Decline \u201C{ $name }\u201D? You will no longer be part of it: to get it back, { $who } has to share it again.
offer-downloaded = \u201C{ $name }\u201D is on this computer.
offer-refused = You declined \u201C{ $name }\u201D.
offer-left = You are no longer part of \u201C{ $name }\u201D.
offer-handover-done = \u201C{ $name }\u201D is now yours.
offer-handover-refused = You declined the handover of \u201C{ $name }\u201D.
offer-doc-taken = \u201C{ $title }\u201D is now yours.
offer-doc-refused = You declined \u201C{ $title }\u201D.
offer-sent = You offered \u201C{ $name }\u201D to { $username }: it becomes theirs when they accept it in their app.
offer-doc-sent = You offered \u201C{ $title }\u201D to { $username }: it becomes theirs when they accept it in their app.
offer-handed-over = \u201C{ $name }\u201D now belongs to { $to }: the copy on this computer has been deleted.
w-quota-usato-su = { $usato } of { $quota }
w-quota-usato-senza-limite = { $usato }, no limit
w-quota-titolo = Space on the sync server, in MB: empty for the server quota, 0 for no limit
w-quota-non-valida = the quota is a whole number of MB (empty for the server one)
ch-voce = Delete the history\u2026
ch-titolo-breve = Delete the history
ch-titolo = Delete the history of \u201C{ $title }\u201D
ch-quali = Of which items
ch-solo-elemento = Only \u201C{ $title }\u201D
ch-anche-contenuti = Also what it contains ({ $n ->
    [one] one item
   *[other] { $n } items
  })
ch-dove = Where
ch-dal-server = From the server
ch-dal-server-aiuto = frees the quota; it stays on this computer, it disappears from the other linked computers
ch-da-qui = From this computer
ch-da-qui-aiuto = the server keeps it and it does not come back here
ch-ovunque = From this computer and the server
ch-ovunque-aiuto = it disappears completely
ch-qui-uso = On this computer: { $n ->
    [one] one revision
   *[other] { $n } revisions
  } ({ $size }).
ch-server-uso = On the server: { $n ->
    [one] one revision
   *[other] { $n } revisions
  }.
ch-non-sincronizzato = The space does not sync: only from this computer.
ch-nota = The text and who wrote it stay; the saved versions and the changes over time are lost. The history starts again with the next change.
ch-elimina = Delete the history
ch-in-corso = Deleting the history\u2026
ch-fatto = History deleted: { $n } revisions here ({ $size }), { $server } from the server.
tree-reveal-locked = The space is encrypted and locked: open it first to see its tree.
tree-reveal-failed = Cannot find where it is in the tree: { $message }
tree-reveal-not-found = The item is not visible in the tree (perhaps a filter or a branch that is not shared).

# Splitting a document into children (6 December 2026)
split-menu = Split\u2026
split-title = Split \xAB{ $title }\xBB
split-break = Break
split-heading = Heading { $n }
split-scene = Scene break
split-type = Children type
split-stays = { $n ->
    [one] (stays here: one block before the first break)
   *[other] (stays here: { $n } blocks before the first break)
}
split-words = { $n ->
    [one] one word
   *[other] { $n } words
}
split-note = The children's text stays in the document as a proposal to delete: you decide, one at a time, after comparing.
split-do = Split
split-busy = Splitting \xAB{ $title }\xBB\u2026
split-done = { $n ->
    [one] One child created
   *[other] { $n } children created
}
split-none = This document has no headings or scene breaks to split at.
sugg-action-range = { $n ->
    [one] delete one block
   *[other] delete { $n } blocks
}
sugg-action-range-copied = { $n ->
    [one] delete one block, copied into \xAB{ $title }\xBB
   *[other] delete { $n } blocks, copied into \xAB{ $title }\xBB
}
sugg-open-copy = Open \xAB{ $title }\xBB
sugg-open-copy-untitled = Open the copy
sugg-range-changed = The text has changed

## Interface languages (View \u2192 Languages\u2026)

lingue-titolo = Languages
lingue-intro = The interface languages: the built-in ones and the installed packs. A pack is installed from a ".lingua.json" file.
lingue-incorporata = built in
lingue-ufficiale = official
lingue-non-ufficiale = unofficial
lingue-versione = version { $versione }
lingue-completezza = { $percento }% translated
lingue-togli = Remove
lingue-guasti-titolo = Files that do not load
lingue-catalogo-titolo = From the catalogue
lingue-catalogo-aggiorna = Refresh the list
lingue-catalogo-carico = Loading the catalogue\u2026
lingue-catalogo-vuoto = The catalogue has no languages.
lingue-catalogo-installa = Install
lingue-catalogo-aggiorna-lingua = Update
lingue-catalogo-gia = already installed
lingue-catalogo-piu-nuova = you already have version { $versione }
lingue-installa-file = Install from file\u2026
lingue-base-scarica = Download the base package\u2026
lingue-base-salvato = Base package saved
lingue-installa-comunque = Install anyway
lingue-annulla = Cancel
lingue-non-ufficiale-avviso = This pack is not signed by the Scrivistorie project: its texts may be wrong or misleading.
`;function Lo(){try{return JSON.parse(document.getElementById("ui-texts")?.textContent||"null")||void 0}catch{return}}var ce=Lo();Ee({it:`${De}
${Le}`,en:`${Pe}
${Re}`},ce&&ce.tag||(document.documentElement.lang||"it").split("-")[0],ce);function i(o,e={},...t){let n=document.createElement(o);for(let[r,s]of Object.entries(e))s===!1||s==null||(r==="class"?n.className=s:r==="value"?n.value=s:r.startsWith("on")?n.addEventListener(r.slice(2),s):n.setAttribute(r,s===!0?"":s));for(let r of t.flat())r!=null&&n.append(r);return n}var Oe={autocapitalize:"none",autocorrect:"off",spellcheck:"false"},yt={inputmode:"url",...Oe},Fe={inputmode:"email",...Oe};var Z=o=>{if(!o)return"0 MB";let e=o/(1024*1024);return e<1?`${Math.max(1,Math.round(o/1024))} KB`:e>=1024?`${(e/1024).toFixed(1)} GB`:`${e<10?e.toFixed(1):Math.round(e)} MB`};function Me(o,e,...t){document.getElementById(o)?.remove();let n=i("dialog",{id:o,class:"dialog people-dialog"},i("div",{class:"dialog-title-row"},i("h2",{},e),i("button",{type:"button",class:"icon-btn","aria-label":a("close"),onclick:()=>n.close()},"\u2715")),...t);return n.addEventListener("close",()=>n.remove()),document.body.append(n),n.showModal(),n}async function $(o,e,t){let n=await fetch(e,{method:o,headers:t!==void 0?{"Content-Type":"application/json"}:{},body:t!==void 0?JSON.stringify(t):void 0,credentials:"same-origin"}),r=n.status===204?{}:await n.json().catch(()=>({}));if(!n.ok){let s=new Error(r.message||a("w-errore",{status:n.status}));throw s.status=n.status,s}return r}var _e=1024*1024;function Po(o,e,t){let n=i("span",{class:"meta people-quota-usage"}),r=u=>{n.textContent=u.quota?a("w-quota-usato-su",{usato:Z(u.usato),quota:Z(u.quota)}):a("w-quota-usato-senza-limite",{usato:Z(u.usato)})};r(o.quota);let s=i("input",{type:"number",min:"0",step:"1",class:"people-quota-input","data-quota":o.username,value:o.quota.personale==null?"":String(Math.round(o.quota.personale/_e)),placeholder:e?String(Math.round(e/_e)):"\u221E",title:a("w-quota-titolo")});return s.addEventListener("change",async()=>{let u=s.value.trim();if(u!==""&&!/^\d+$/.test(u)){t.show(a("w-quota-non-valida"));return}try{let v=await $("POST",`/api/users/${o.id}/quota`,{mb:u===""?null:Number(u)});r(v),t.show("")}catch(v){t.show(v.message)}}),i("label",{class:"people-quota"},n,s,i("span",{class:"meta"},"MB"))}function X(o){return o?new Date(o*1e3).toLocaleDateString(le(),{day:"numeric",month:"short",year:"numeric"}):"\u2014"}function je(){let o=i("p",{class:"dialog-error",role:"alert",hidden:!0});return o.show=e=>{o.textContent=e,o.hidden=!e,e&&o.scrollIntoView?.({block:"nearest"})},o}function de(o,e){let t=i("input",{class:"people-secret",readonly:!0,value:e,onfocus:n=>n.target.select()});return i("div",{class:"people-link"},i("p",{class:"meta"},o),i("div",{class:"row"},t,i("button",{type:"button",class:"btn-small",onclick:async n=>{try{await navigator.clipboard.writeText(e),n.target.textContent=a("w-copiato")}catch{t.select()}}},a("w-copia"))))}function Ue(o){return o?new Date(o*1e3).toLocaleString(le(),{day:"numeric",month:"short",year:"numeric",hour:"2-digit",minute:"2-digit"}):"\u2014"}function Ro(o){if(!o)return a("ppl-unknown-program");let e=/Edg\//.test(o)?"Edge":/Firefox\//.test(o)?"Firefox":/Chrome\//.test(o)?"Chrome":/Safari\//.test(o)?"Safari":o.split(/[ /]/)[0],t=/Windows/.test(o)?"Windows":/Android/.test(o)?"Android":/iPhone|iPad/.test(o)?"iOS":/Mac OS X/.test(o)?"macOS":/Linux/.test(o)?"Linux":"";return t?a("w-testo-5",{browser:e,os:t}):e}async function Be(o){let e;try{e=await $("GET","/api/account")}catch(p){o.replaceChildren(i("p",{class:"dialog-error",role:"alert"},p.message));return}let t=je(),n=i("input",{name:"name",value:e.name,autocomplete:"name"}),r=i("form",{class:"people-form"},i("label",{},a("w-nome-come-ti-vedono-altri"),n),i("button",{class:"btn-small",type:"submit"},a("w-salva-nome")));r.addEventListener("submit",async p=>{p.preventDefault();try{await $("POST","/api/account/name",{name:n.value}),t.show(""),p.submitter&&(p.submitter.textContent=a("w-salvato-2"))}catch(m){t.show(m.message)}});let s=i("input",{name:"email",type:"email",value:e.email||"",autocomplete:"email"}),u=i("p",{class:"meta"}),v=p=>{u.textContent=p.email?p.email_confirmed?a("w-mail-confermata"):a("w-mail-non-ancora-confermata-conferma"):a("w-senza-mail-entri-solo-nome")};v(e);let q=i("input",{name:"password",type:"password",autocomplete:"current-password",required:!0}),E=i("form",{class:"people-form"},i("label",{},a("w-mail-anche-entrare"),s),i("label",{},a("w-password-attuale"),q),i("button",{class:"btn-small",type:"submit"},a("w-salva-mail")),u);E.addEventListener("submit",async p=>{p.preventDefault();try{let m=await $("POST","/api/account/email",{email:s.value,password:q.value});q.value="",s.value=m.email||"",v(m),t.show("")}catch(m){t.show(m.message)}});let z=i("input",{type:"checkbox",name:"mail_commerciali"});z.checked=!!e.mail_commerciali,z.addEventListener("change",async()=>{try{let p=await $("POST","/api/account/consensi",{mail_commerciali:z.checked});z.checked=!!p.mail_commerciali,T(p.consensi),t.show("")}catch(p){z.checked=!z.checked,t.show(p.message)}});let D={termini:a("register-terms"),privacy:"Privacy Policy",clausole:a("w-clausole-approvate-parte-artt-1341"),mail_servizio:a("w-comunicazioni-tecniche"),mail_commerciali:a("w-comunicazioni-commerciali")},k=i("ul",{class:"consent-list meta"}),T=p=>{k.replaceChildren(...(p||[]).map(m=>{let S=a(m.tipo==="mail_commerciali"?m.versione==="no"?"ppl-consent-denied":"ppl-consent-given":"ppl-consent-accepted"),B=m.versione&&/^(https?:|\/)/.test(m.versione)?i("a",{href:m.versione,target:"_blank",rel:"noopener"},a("ppl-consent-text")):null;return i("li",{},a("ppl-consent-line",{name:D[m.tipo]||m.tipo,what:S,date:X(m.quando)}),...B?[" \xB7 ",B]:[])}))};T(e.consensi);let O=i("section",{},i("h3",{},a("register-consents")),i("label",{class:"check"},z,a("w-ricevo-comunicazioni-commerciali")),(e.consensi||[]).length?k:i("p",{class:"meta"},a("w-nessun-consenso-registrato-account-creato"))),A=e.min_password||12,I=i("input",{type:"password",autocomplete:"current-password",required:!0}),w=i("input",{type:"password",autocomplete:"new-password",minlength:A,required:!0}),h=i("input",{type:"password",autocomplete:"new-password",minlength:A,required:!0}),g=i("form",{class:"people-form"},i("label",{},a("w-password-attuale"),I),i("label",{},a("w-password-nuova-almeno-caratteri-frase",{min:A}),w),i("label",{},a("w-ripeti-password-nuova"),h),i("button",{class:"btn-small",type:"submit"},a("w-cambia-password-2")));g.addEventListener("submit",async p=>{if(p.preventDefault(),w.value!==h.value)return t.show(a("w-due-password-nuove-non-coincidono"));try{await $("POST","/api/account/password",{old:I.value,new:w.value}),g.reset(),t.show(""),g.append(i("p",{class:"meta"},a("w-password-cambiata-altre-sessioni-sono")))}catch(m){t.show(m.message)}});let d=i("ul",{class:"people-list"}),y=p=>{let m=i("li",{},i("span",{class:"people-name"},p.device?`\u{1F4BB} ${p.name}`:p.name),i("span",{class:"meta"},a(p.device?"ppl-key-connected":"ppl-key-created",{date:X(p.created)})+" \xB7 "+(p.last_used?a("ppl-key-used",{date:X(p.last_used)}):a("ppl-key-never"))),i("button",{type:"button",class:"btn-small danger",onclick:async()=>{try{if(p.device&&!window.confirm(a("w-scollegare-app-quel-computer-smettera",{name:p.name})))return;await $("DELETE",`/api/account/keys/${p.id}`),m.remove()}catch(S){t.show(S.message)}}},p.device?a("w-scollega"):a("w-revoca")));d.append(m)};e.keys.forEach(y);let C=i("ul",{class:"people-list session-list"}),N=async()=>{try{let p=await $("GET","/api/account/sessioni");C.replaceChildren(...p.map(m=>i("li",{"data-session":m.id},i("span",{class:"people-name"},Ro(m.agent),m.current?i("span",{class:"session-current"}," "+a("w-questa")):""),i("span",{class:"meta"},[m.address,a("w-entrato",{v0:Ue(m.created)}),m.last_seen?a("w-ultimo-uso",{v0:Ue(m.last_seen)}):""].filter(Boolean).join(" \xB7 ")),m.current?null:i("button",{type:"button",class:"btn-small",onclick:async()=>{try{await $("DELETE",`/api/account/sessioni/${m.id}`),await N()}catch(S){t.show(S.message)}}},a("logout"))))),F.disabled=p.filter(m=>!m.current).length===0}catch(p){t.show(p.message)}},F=i("button",{type:"button",class:"btn-small",onclick:async()=>{try{await $("POST","/api/account/sessioni/altre"),await N()}catch(p){t.show(p.message)}}},a("w-esci-tutti-altri-dispositivi"));N();let l=i("div"),f=i("button",{type:"button",class:"btn-small btn-danger",onclick:async()=>{let p;try{p=await $("GET","/api/account/eliminazione")}catch(oe){return t.show(oe.message)}if(p.ultimo_admin){l.replaceChildren(i("p",{},a("w-sei-ultimo-amministratore-server-prima")));return}let m=i("input",{type:"password",name:"elimina-password",autocomplete:"current-password",required:!0}),S=i("input",{name:"elimina-utente",autocomplete:"off",...Fe,required:!0}),B=i("form",{class:"people-form danger-form"},i("ul",{class:"danger-list"},i("li",{},p.spazi?a("ppl-spaces-deleted",{n:p.spazi}):a("w-non-hai-spazi-tuoi")),p.persone?i("li",{},a("ppl-lose-access",{n:p.persone})):null,i("li",{},a("w-tuoi-commenti-tue-proposte-negli")),i("li",{},a("w-hai-giorni-ripensarci-entrando-password",{giorni:p.giorni}))),i("p",{},i("a",{href:"/api/account/dati",download:""},a("w-scarica-prima-tuoi-dati")),"."),i("label",{},a("w-tua-password"),m),i("label",{},a("w-confermare-scrivi-tuo-nome-utente",{username:p.username}),S),i("div",{class:"danger-actions"},i("button",{class:"btn-small btn-danger",type:"submit"},a("w-elimina-mio-account")),i("button",{class:"btn-small",type:"button",onclick:()=>l.replaceChildren(f)},a("w-lascia-stare"))));B.addEventListener("submit",async oe=>{oe.preventDefault();try{let te=await $("POST","/api/account/elimina",{password:m.value,username:S.value});o.replaceChildren(i("h2",{},a("w-account-eliminazione")),i("p",{class:"lead"},a("w-tuo-account-sara-eliminato-tuoi",{data:te.data})),i("p",{},i("a",{href:"/login"},a("invite-go-login"))))}catch(te){t.show(te.message)}}),l.replaceChildren(B),m.focus()}},a("w-elimina-account"));l.append(f),o.replaceChildren(i("p",{class:"meta"},e.admin?a("ppl-username-admin",{username:e.username}):a("ppl-username",{username:e.username})),t,i("div",{class:"account-grid"},i("div",{},i("section",{},i("h3",{},a("name")),r),i("section",{},i("h3",{},a("email")),E)),i("div",{},i("section",{},i("h3",{},a("password")),g),O)),i("section",{},i("h3",{},a("w-sessioni-aperte")),i("p",{class:"meta"},a("w-browser-dispositivi-cui-sei-entrato")),C,F),i("section",{},i("h3",{},a("w-chiavi-api-dispositivi")),i("p",{class:"meta"},a("w-computer-app-collegata-collegano-sincronizzazione")),d),i("section",{},i("h3",{},"I tuoi dati"),i("p",{class:"meta"},a("w-archivio-zip-tuoi-spazi-formato")),i("a",{class:"btn-small",href:"/api/account/dati",download:""},a("w-scarica-miei-dati"))),i("section",{class:"danger-zone"},i("h3",{},a("w-elimina-account-2")),i("p",{class:"meta"},a("w-elimina-account-tuoi-spazi-hai")),l))}async function Ge(){let o=je(),e=i("ul",{class:"people-list"}),t=i("div"),n=window.location.origin,r=async()=>{let g=await $("GET","/api/users");e.replaceChildren(),s.replaceChildren(),v.replaceChildren();for(let d of g.users){let y=i("input",{type:"checkbox",checked:d.admin});y.addEventListener("change",async()=>{try{await $("POST",`/api/users/${d.id}`,{admin:y.checked}),o.show("")}catch(c){y.checked=!y.checked,o.show(c.message)}});let C=i("button",{type:"button",class:"btn-small"},d.disabled?a("w-riattiva"):a("w-disattiva"));C.addEventListener("click",async()=>{try{await $("POST",`/api/users/${d.id}`,{disabled:!d.disabled}),await r()}catch(c){o.show(c.message)}});let N=i("button",{type:"button",class:"btn-small",title:a("w-link-scegliere-password-nuova-mandare")},a("w-nuova-password"));N.addEventListener("click",async()=>{try{let c=await $("POST",`/api/users/${d.id}/reset`);t.replaceChildren(de(a("w-link-password-nuova-valido-giorni",{username:d.username,expires_days:c.expires_days}),n+c.path))}catch(c){o.show(c.message)}});let F=i("span",{class:"meta"},[d.username,d.email?d.email_confirmed?d.email:a("ppl-email-unconfirmed",{email:d.email}):a("w-senza-mail"),d.status==="attivo"?d.last_login?a("w-ultimo-accesso",{v0:new Date(d.last_login*1e3).toLocaleDateString()}):a("w-mai-entrato"):"",d.disabled?"disattivato":""].filter(Boolean).join(" \xB7 "));if(d.status==="in_eliminazione"){let c=i("button",{type:"button",class:"btn-small btn-danger","data-elimina":d.username,title:a("w-elimina-ora-account-spazi-senza"),onclick:async()=>{if(window.confirm(a("w-eliminare-subito-account-suoi-spazi",{username:d.username})))try{await $("POST",`/api/users/${d.id}/elimina-subito`),await r()}catch(f){o.show(f.message)}}},a("w-elimina-subito"));v.append(i("li",{class:"people-waiting"},i("span",{class:"people-name"},d.name),i("span",{class:"meta"},a("w-sara-eliminato",{username:d.username,v1:X(d.delete_at)})),c));continue}if(d.status!=="attivo"){let c=p=>async()=>{try{await $("POST",`/api/users/${d.id}/${p}`),await r()}catch(m){o.show(m.message)}},f=d.status==="da_approvare"?[i("button",{type:"button",class:"btn-small btn-primary","data-approva":d.username,onclick:c("approva")},a("w-approva")),i("button",{type:"button",class:"btn-small","data-rifiuta":d.username,onclick:c("rifiuta")},a("det-reject"))]:[i("button",{type:"button",class:"btn-small","data-rifiuta":d.username,onclick:c("rifiuta"),title:a("w-toglie-iscrizione-mail-nome-utente")},a("det-image-remove"))];s.append(i("li",{class:"people-waiting"},i("span",{class:"people-name"},d.name),F,i("span",{class:"people-status"},d.status==="da_approvare"?a("w-approvare"):a("w-mail-confermare")),...f));continue}let l=i("button",{type:"button",class:"btn-small btn-danger","data-elimina-account":d.username,title:a("w-utente-elimina-titolo"),onclick:async()=>{if(window.confirm(a("w-eliminare-account-tutti-dati",{username:d.username})))try{let c=await $("POST",`/api/users/${d.id}/elimina`);await r(),t.replaceChildren(i("p",{class:"meta",role:"status"},a("w-account-eliminato-spazi",{username:d.username,spazi:c.spazi})))}catch(c){o.show(c.message)}}},a("w-utente-elimina"));e.append(i("li",{class:d.disabled?"people-disabled":""},i("span",{class:"people-name"},d.name),F,i("label",{class:"check",title:a("w-gestisce-utenti-pacchetto-standard-non")},y," "+a("w-amministratore-2")),...d.quota?[Po(d,g.quota_server,o)]:[],N,C,...d.id===g.me?[]:[l]))}A.textContent=g.pending_invites?a("w-inviti-non-ancora-usati",{pending_invites:g.pending_invites}):"",u.hidden=!s.children.length,q.hidden=!v.children.length,await O()},s=i("ul",{class:"people-list"}),u=i("section",{hidden:!0},i("h3",{},a("w-iscrizioni-attesa")),s),v=i("ul",{class:"people-list"}),q=i("section",{hidden:!0},i("h3",{},a("w-account-eliminazione-2")),i("p",{class:"meta"},a("w-hanno-chiesto-essere-eliminati-loro")),v),E=[["invito",a("w-solo-invito"),a("w-entra-solo-invito-amministratore")],["libera",a("w-iscrizione-libera"),a("w-chiunque-iscrive-dalla-pagina-d")],["approvazione",a("w-iscrizione-approvazione"),a("w-chiunque-iscrive-conferma-mail-poi")]],z=i("p",{class:"meta"}),D=i("fieldset",{class:"iscrizioni-modes"},i("legend",{},a("w-come-entra-questo-server")),...E.map(([g,d,y])=>i("label",{class:"iscrizioni-mode"},i("input",{type:"radio",name:"iscrizioni",value:g,onchange:async C=>{try{k=await $("PUT","/api/server/iscrizioni",{modalita:C.target.value}),o.show(""),T()}catch(N){o.show(N.message),T()}}}),i("span",{},i("strong",{},d),i("span",{class:"meta"},` \u2014 ${y}`)))),z),k=null,T=()=>{if(!k)return;for(let d of D.querySelectorAll("input[name=iscrizioni]"))d.checked=d.value===k.modalita,d.disabled=k.bloccata||d.value!=="invito"&&!k.mail;let g=[];k.bloccata&&g.push(a("w-modalita-fissata-file-configurazione-server")),k.mail||g.push(a("w-server-non-spedisce-mail-manca")),(k.termini||k.privacy)&&g.push(a("w-iscrizione-chiede-accettare-termini-informativa")),k.domini?.length&&g.push(a("w-solo-mail",{v0:k.domini.join(", ")})),z.textContent=g.join(" ")},O=async()=>{try{k=await $("GET","/api/server/iscrizioni"),T()}catch(g){o.show(g.message)}},A=i("p",{class:"meta"}),I=i("input",{type:"checkbox"}),w=i("input",{type:"email",name:"invito-mail",placeholder:a("w-mail-facoltativa-invito-parte-se")}),h=i("button",{type:"button",class:"btn-primary"},a("w-crea-invito"));h.addEventListener("click",async()=>{try{let g=await $("POST","/api/users/invites",{admin:I.checked,email:w.value}),d=I.checked?" "+a("w-amministratore"):"";t.replaceChildren(g.sent_to?de(a("w-invito-mandato-valido-giorni-link",{who:d,sent_to:g.sent_to,expires_days:g.expires_days}),n+g.path):de(a("w-invito-valido-giorni-mandalo-chi",{who:d,expires_days:g.expires_days}),n+g.path)),w.value="",await r()}catch(g){o.show(g.message)}});try{await r()}catch(g){o.show(g.message)}Me("users-dialog",a("w-utenti"),o,i("section",{},i("h3",{},a("w-iscrizioni")),D),u,q,i("section",{},i("h3",{},a("home-account")),i("p",{class:"meta"},a("w-chi-disattivato-non-entra-piu")),e),i("section",{},i("h3",{},a("w-inviti")),A,i("div",{class:"people-form people-inline"},w,h,i("label",{class:"check"},I," "+a("w-come-amministratore"))),t))}var Y=class extends Error{constructor(e,t){super(t&&t.message||a("w-errore",{status:e})),this.status=e,this.body=t}};async function _(o,e,t,n={}){let r=!!n.grezzo,s=await fetch(e,{method:o,headers:t?{"Content-Type":r?"application/octet-stream":"application/json"}:{},body:t?r?t:JSON.stringify(t):void 0,credentials:"same-origin"}),u=await s.text(),v=u?JSON.parse(u):null;if(s.status===401&&window.dispatchEvent(new CustomEvent("cs:auth-lost")),s.status===423&&v&&v.error==="locked"&&window.dispatchEvent(new CustomEvent("cs:space-locked",{detail:{space:v.details&&v.details[0]}})),!s.ok)throw new Y(s.status,v);return v}var ee=typeof window<"u"&&window.__SCRIVISTORIE_APP__||null;async function We(o,e){if(!ee){let r=URL.createObjectURL(o),s=document.createElement("a");return s.href=r,s.download=e,document.body.append(s),s.click(),s.remove(),setTimeout(()=>URL.revokeObjectURL(r),1e4),{name:e}}let t=await fetch(`/api/app/salva?${new URLSearchParams({nome:e})}`,{method:"POST",headers:{"Content-Type":"application/octet-stream"},body:o,credentials:"same-origin"}),n=await t.json().catch(()=>({}));if(!t.ok)throw new Error(n.message||a("w-errore",{status:t.status}));return n.annullato?null:{name:n.nome||e,path:n.percorso}}async function He(o,e){try{return await _("POST",`/api/lingue${e?"?conferma=1":""}`,o,{grezzo:!0}),{fatto:!0}}catch(t){if(t instanceof Y&&t.status===409&&t.body&&t.body.non_ufficiale)return{anteprima:t.body};throw t}}function Oo(o,{onSi:e,onNo:t}){let n=o.avvisi||[],r=i("button",{type:"button",class:"btn-primary","data-lingue-conferma":""},a("lingue-installa-comunque")),s=i("button",{type:"button","data-lingue-annulla":""},a("lingue-annulla"));return r.addEventListener("click",()=>{r.disabled=s.disabled=!0,e()}),s.addEventListener("click",t),i("div",{class:"lingue-conferma",role:"alert"},i("p",{class:"lingue-avviso"},a("lingue-non-ufficiale-avviso")),i("p",{},i("strong",{},o.nome),` (${o.lingua}) \xB7 ${a("lingue-versione",{versione:o.versione})} \xB7 ${a("lingue-completezza",{percento:o.completezza})}`),n.length?i("ul",{class:"lingue-avvisi"},...n.map(u=>i("li",{},u))):null,i("div",{class:"dialog-buttons"},s,r))}async function Ve({toast:o}){let e;try{e=await _("GET","/api/lingue")}catch(w){o(w.message,"error");return}let t=i("ul",{class:"lingue-lista"}),n=i("div",{class:"lingue-guasti"}),r=i("div",{class:"lingue-area"}),s=i("section",{class:"lingue-catalogo"},i("h3",{},a("lingue-catalogo-titolo"))),u=()=>location.reload(),v=e.gestione!==!1;s.hidden=!v||!e.catalogo;let q=i("ul",{class:"lingue-lista","data-lingue-catalogo-lista":""}),E=i("p",{class:"muted"}),z=i("button",{type:"button",class:"btn-small","data-lingue-catalogo-aggiorna":""},a("lingue-catalogo-aggiorna"));s.append(E,q,i("div",{class:"dialog-buttons"},z));let D=async()=>{z.disabled=!0,E.textContent=a("lingue-catalogo-carico"),q.replaceChildren();try{let w=await _("GET","/api/lingue/catalogo");E.textContent=w.lingue.length?"":a("lingue-catalogo-vuoto"),q.replaceChildren(...w.lingue.map(h=>{let g=h.installata===h.versione,d=h.installata!=null&&h.installata<h.versione,y;return g?y=i("span",{class:"muted"},a("lingue-catalogo-gia")):h.installata!=null&&h.installata>h.versione?y=i("span",{class:"muted"},a("lingue-catalogo-piu-nuova",{versione:h.installata})):(y=i("button",{type:"button",class:"btn-small","data-lingue-catalogo-installa":h.lingua},d?a("lingue-catalogo-aggiorna-lingua"):a("lingue-catalogo-installa")),y.addEventListener("click",async()=>{y.disabled=!0;try{await _("POST",`/api/lingue/catalogo/${encodeURIComponent(h.lingua)}`),u()}catch(C){y.disabled=!1,E.textContent=C.message}})),i("li",{"data-lingua-catalogo":h.lingua},i("span",{class:"lingue-nome"},h.nome,i("small",{},` ${h.lingua}`)),i("span",{class:"lingue-stato"},[a("lingue-versione",{versione:h.versione}),a("lingue-completezza",{percento:h.completezza})].join(" \xB7 ")),i("span",{class:"dict-actions"},y))}))}catch(w){E.textContent=w.message}finally{z.disabled=!1}};z.addEventListener("click",D),t.replaceChildren(...e.lingue.map(w=>{let h=w.pacchetto,g=h?[h.ufficiale?a("lingue-ufficiale"):a("lingue-non-ufficiale"),a("lingue-versione",{versione:h.versione}),a("lingue-completezza",{percento:h.completezza})].join(" \xB7 "):a("lingue-incorporata"),d=[];if(h&&v){let y=i("button",{type:"button",class:"btn-small","data-lingua-togli":w.tag},a("lingue-togli"));y.addEventListener("click",async()=>{y.disabled=!0;try{await _("DELETE",`/api/lingue/${encodeURIComponent(w.tag)}`),u()}catch(C){y.disabled=!1,o(C.message,"error")}}),d.push(y)}return i("li",{"data-lingua":w.tag},i("span",{class:"lingue-nome",lang:w.tag,dir:w.direzione},w.nome,i("small",{},` ${w.tag}`)),i("span",{class:"lingue-stato"},g),i("span",{class:"dict-actions"},...d),h&&h.avvisi&&h.avvisi.length?i("ul",{class:"lingue-avvisi"},...h.avvisi.map(y=>i("li",{},y))):null)})),n.replaceChildren(...e.guasti&&e.guasti.length?[i("h3",{},a("lingue-guasti-titolo")),i("ul",{class:"lingue-avvisi"},...e.guasti.map(w=>i("li",{},i("code",{},w.file),`: ${w.errore}`)))]:[]);let T=i("input",{type:"file",accept:".json,.zip,application/json,application/zip",hidden:!0,"data-lingue-file":""}),O=i("button",{type:"button",class:"btn-primary","data-lingue-installa":""},a("lingue-installa-file"));O.addEventListener("click",()=>T.click()),T.addEventListener("change",async()=>{let w=T.files[0];if(T.value="",!!w){r.replaceChildren();try{let h=await He(w,!1);if(h.anteprima){r.replaceChildren(Oo(h.anteprima,{onSi:async()=>{try{await He(w,!0),u()}catch(g){r.replaceChildren(),o(g.message,"error")}},onNo:()=>r.replaceChildren()}));return}u()}catch(h){o(h.message,"error")}}});let A=i("button",{type:"button","data-lingue-base":""},a("lingue-base-scarica"));A.addEventListener("click",async()=>{A.disabled=!0;try{let w=await fetch("/api/lingue/base.zip",{credentials:"same-origin"});if(!w.ok){let d=await w.json().catch(()=>({}));throw new Error(d.message||a("w-errore",{status:w.status}))}let h=/filename="([^"]+)"/.exec(w.headers.get("Content-Disposition")||""),g=await We(await w.blob(),h?h[1]:"scrivistorie-lingua-base.zip");g&&o(`${a("lingue-base-salvato")}: ${g.name}`)}catch(w){o(w.message,"error")}finally{A.disabled=!1}});let I=i("dialog",{class:"dialog lingue-dialog"},i("form",{method:"dialog"},i("h2",{},a("lingue-titolo")),i("p",{class:"muted"},a("lingue-intro")),t,n,r,s,i("div",{class:"dialog-buttons"},T,A,v?O:null,i("button",{type:"submit"},a("spell-close")))));I.addEventListener("close",()=>I.remove()),document.body.append(I),I.showModal(),v&&e.catalogo&&D()}function Ye(o,e,t=!0){return new Promise(n=>{let r=i("dialog",{class:"dialog confirm-dialog"},i("p",{},o),i("div",{class:"dialog-buttons"},i("button",{type:"button",value:"no"},a("menu-undo")),i("button",{type:"button",value:"yes",class:t?"btn-primary btn-danger-solid":"btn-primary"},e))),s=u=>{r.close(),r.remove(),n(u)};r.addEventListener("click",u=>{let v=u.target.closest("button");v&&s(v.value==="yes")}),r.addEventListener("cancel",u=>{u.preventDefault(),s(!1)}),document.body.append(r),r.showModal(),r.querySelector('button[value="yes"]').focus()})}async function Qe({before:o}={}){if(ee&&ee.server||await Ye(a("w-spegnere-scrivistorie-testo-sospeso-viene"),a("w-spegni"),!1)){o&&await o();try{await _("POST","/api/shutdown")}catch(t){if(t.status)throw t}window.dispatchEvent(new Event("cs:shutdown")),document.title=a("w-scrivistorie-spento"),document.body.replaceChildren(i("main",{class:"home shutdown-page"},i("h1",{class:"brand-big"},"Scrivistorie"),i("p",{class:"lead"},a("w-scrivistorie-spento-puoi-chiudere-questa")),i("p",{class:"meta"},a("w-riaprirlo-lancia-nuovo-programma-riapre"))))}}var pe="cs-theme",ge=window.matchMedia("(prefers-color-scheme: dark)");function me(){try{let o=localStorage.getItem(pe);return o==="light"||o==="dark"?o:"auto"}catch{return"auto"}}function Fo(){let o=me();return o==="auto"?ge.matches?"dark":"light":o}function Ke(o){try{o==="auto"?localStorage.removeItem(pe):localStorage.setItem(pe,o)}catch{}ue(o)}function ue(o){let e=document.documentElement;o==="auto"?delete e.dataset.theme:e.dataset.theme=o;for(let n of document.querySelectorAll("[data-theme-set]"))n.setAttribute("aria-checked",String(n.dataset.themeSet===o));let t=o==="auto"?ge.matches?"dark":"light":o;for(let n of document.querySelectorAll("[data-theme-toggle]"))n.textContent=t==="dark"?"\u2600":"\u263E",n.title=t==="dark"?a("theme-to-light"):a("theme-to-dark")}var he="cs-editor-width",Je=["stretta","media","piena"],Mo={stretta:"width-narrow",media:"width-medium",piena:"width-full"};function _o(){try{let o=localStorage.getItem(he);return Je.includes(o)?o:"stretta"}catch{return"stretta"}}function Uo(o){if(Je.includes(o)){try{o==="stretta"?localStorage.removeItem(he):localStorage.setItem(he,o)}catch{}Ze(o)}}function Ze(o){let e=document.documentElement;o==="stretta"?delete e.dataset.editorWidth:e.dataset.editorWidth=o;for(let t of document.querySelectorAll("[data-width-set]"))t.setAttribute("aria-checked",String(t.dataset.widthSet===o));for(let t of document.querySelectorAll('[data-cmd="width"]'))t.title=a("tb-width-current",{width:a(Mo[o])})}function Xe(){ue(me()),Ze(_o()),ge.addEventListener("change",()=>ue(me())),document.addEventListener("click",o=>{let e=o.target.closest("[data-theme-set]");if(e)return Ke(e.dataset.themeSet);let t=o.target.closest("[data-width-set]");if(t)return Uo(t.dataset.widthSet);o.target.closest("[data-theme-toggle]")&&Ke(Fo()==="dark"?"light":"dark")})}function eo(o,e="info",t=5e3){let n=document.getElementById("toasts");if(!n)return;let r=i("div",{class:`toast toast-${e}`,role:e==="error"?"alert":"status"},o);n.append(r),setTimeout(()=>r.remove(),t)}var jo={users:()=>Ge(),languages:()=>Ve({toast:eo}),shutdown:()=>Qe()};document.addEventListener("DOMContentLoaded",()=>{Xe(),Ne(),document.addEventListener("click",e=>{let t=e.target.closest("[data-action]"),n=t&&jo[t.dataset.action];n&&(e.preventDefault(),n().catch(r=>eo(r.message,"error")))});let o=document.getElementById("profilo");o&&Be(o)});})();
