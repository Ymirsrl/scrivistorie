package eu.scrivistorie.Scrivistorie

import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.View
import android.view.WindowManager
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  private var pagina: WebView? = null

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // La pagina sta tra le barre del sistema e sopra la tastiera: così la riga che si scrive
    // resta visibile.
    val contenuto = findViewById<View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(contenuto) { v, insets ->
      val b = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or
          WindowInsetsCompat.Type.displayCutout() or
          WindowInsetsCompat.Type.ime()
      )
      v.setPadding(b.left, b.top, b.right, b.bottom)
      WindowInsetsCompat.CONSUMED
    }
  }

  // Indietro: prima chiude quello che sta sopra (dialogo, menu, cassetto: `telefono.js`), poi
  // torna alla pagina di prima; dalla prima pagina l'app va in sfondo, senza chiudersi.
  private val indietro = object : OnBackPressedCallback(true) {
    override fun handleOnBackPressed() {
      val w = pagina ?: return
      w.evaluateJavascript("window.scrivistorieIndietro ? window.scrivistorieIndietro() : false") { chiuso ->
        if (chiuso == "true") return@evaluateJavascript
        if (w.canGoBack()) w.goBack() else moveTaskToBack(true)
      }
    }
  }

  // Vince l'ultimo registrato, e il plugin `app` di Tauri registra il suo (che torna solo nella
  // cronologia) dopo `onCreate`: il nostro si rimette in cima ogni volta che l'app torna davanti.
  override fun onResume() {
    super.onResume()
    indietro.remove()
    onBackPressedDispatcher.addCallback(this, indietro)
    orologio.removeCallbacks(guardaSincro)
    orologio.post(guardaSincro)
  }

  override fun onPause() {
    orologio.removeCallbacks(guardaSincro)
    window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    super.onPause()
  }

  // Schermo acceso finché la sincronizzazione lavora (21 dicembre 2026): a schermo spento Android
  // toglie la rete all'app, e lo scaricamento di uno spazio grande si fermava a metà. Lo dice la
  // pagina (`telefono.js`, `window.__scrivistorieSincro`); finito il giro lo schermo torna a
  // spegnersi da solo.
  private val orologio = Handler(Looper.getMainLooper())
  private val guardaSincro = object : Runnable {
    override fun run() {
      pagina?.evaluateJavascript("window.__scrivistorieSincro === true") { attivo ->
        if (attivo == "true") window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
      }
      orologio.postDelayed(this, 2000)
    }
  }

  override fun onWebViewCreate(webView: WebView) {
    pagina = webView
    // Testi un po' più grandi che sul computer (21 dicembre 2026): lo zoom del testo ingrandisce
    // tutte le scritte nella stessa misura. Tiene conto della dimensione dei caratteri scelta
    // nelle impostazioni di Android, che la WebView da sola ignora.
    webView.settings.textZoom = (resources.configuration.fontScale * 112).toInt()
  }
}
