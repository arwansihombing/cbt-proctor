package com.proctor.exam

import android.annotation.SuppressLint
import android.content.Context
import android.net.Uri
import android.view.ActionMode
import android.view.Menu
import android.view.MenuItem
import android.view.ViewGroup
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import android.widget.Toast

/**
 * Lazily instantiates a locked-down WebView ONLY for Link Mode.
 * In API Key Mode (Native Engine), WebView is never instantiated to save ~80-150 MB RAM.
 */
class LockedWebViewHelper(
    private val context: Context,
    private val container: FrameLayout,
) {
    private var webView: WebView? = null
    private var allowedHost: String? = null

    @SuppressLint("SetJavaScriptEnabled")
    fun loadLockedUrl(examUrl: String) {
        val parsed = Uri.parse(examUrl)
        allowedHost = parsed.host?.lowercase()

        WebView.setWebContentsDebuggingEnabled(false)

        val wv = webView ?: object : WebView(context) {
            override fun startActionMode(callback: ActionMode.Callback?): ActionMode? = null
            override fun startActionMode(
                callback: ActionMode.Callback?,
                type: Int,
            ): ActionMode? = null
        }.also { created ->
            created.layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
            configureWebView(created)
            container.removeAllViews()
            container.addView(created)
            webView = created
        }

        wv.loadUrl(examUrl)
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun configureWebView(wv: WebView) {
        wv.isLongClickable = false
        wv.isHapticFeedbackEnabled = false
        wv.setOnLongClickListener { true }

        wv.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            allowFileAccess = false
            allowContentAccess = false
            cacheMode = WebSettings.LOAD_DEFAULT
            setSupportMultipleWindows(false)
            setSupportZoom(false)
            builtInZoomControls = false
            displayZoomControls = false
            mediaPlaybackRequiresUserGesture = true
            @Suppress("DEPRECATION")
            saveFormData = false
        }

        wv.webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(
                view: WebView?,
                request: WebResourceRequest?,
            ): Boolean {
                val target = request?.url ?: return true
                val scheme = target.scheme?.lowercase()
                val host = target.host?.lowercase()

                if (scheme != "https" && scheme != "http") {
                    Toast.makeText(context, "Skema tautan diblokir", Toast.LENGTH_SHORT).show()
                    return true
                }

                val baseHost = allowedHost
                val permitted = baseHost != null &&
                    (host == baseHost || host?.endsWith(".$baseHost") == true)

                if (!permitted) {
                    Toast.makeText(
                        context,
                        "Navigasi keluar domain sekolah diblokir ($host)",
                        Toast.LENGTH_SHORT,
                    ).show()
                    return true
                }
                return false
            }

            override fun onPageFinished(view: WebView?, url: String?) {
                super.onPageFinished(view, url)
                // Disable copy, cut, context menu, text selection, and image saving.
                val lockJs = """
                    (function() {
                        const block = function(e) { e.preventDefault(); return false; };
                        document.addEventListener('contextmenu', block, true);
                        document.addEventListener('copy', block, true);
                        document.addEventListener('cut', block, true);
                        document.addEventListener('selectstart', block, true);
                        document.addEventListener('dragstart', block, true);
                        const style = document.createElement('style');
                        style.innerHTML = '* { -webkit-touch-callout: none !important; -webkit-user-select: none !important; user-select: none !important; }';
                        document.head && document.head.appendChild(style);
                    })();
                """.trimIndent()
                view?.evaluateJavascript(lockJs, null)
            }
        }
    }

    fun destroy() {
        webView?.let { wv ->
            wv.stopLoading()
            wv.loadUrl("about:blank")
            container.removeView(wv)
            wv.destroy()
        }
        webView = null
        allowedHost = null
    }
}
