package com.codync.android

import android.annotation.SuppressLint
import android.content.Context
import android.net.Uri
import android.view.View
import android.view.ViewGroup
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebMessage
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.viewinterop.AndroidView

/** How much of an artifact's page its viewer covers, in dp: the header at its top, the message box over its end. */
internal data class PageCover(val top: Int, val bottom: Int)

/**
 * Artifact `id`'s HTML in a web view of its own: scripts on, no bridge into the app, no files, and an origin of its own,
 * so what it keeps (a tracker's ticks) stays its own. In the viewer a link the user taps opens in the system browser, and
 * the page keeps clear of what `cover` says lies over it, live (null until that is measured: nothing loads before). The
 * card's preview, without a `cover`, follows no link and is hidden from TalkBack. `gone`: the artifact crashed its
 * renderer, so this view can't be used again and the caller drops it.
 */
@Composable internal fun ArtifactWebView(id: String, html: String, gone: () -> Unit, modifier: Modifier = Modifier, cover: (() -> PageCover?)? = null) {
    val context = LocalContext.current
    val links = LocalUriHandler.current
    val onGone by rememberUpdatedState(gone)
    val view = remember(id) { ArtifactView(context, id, interactive = cover != null, { url -> val _ = runCatching { links.openUri(url) } }) { onGone() } }
    // Read in the update, which runs again as the box grows, not in the composition around it.
    AndroidView({ view }, modifier, onRelease = ArtifactView::destroy, update = {
        if (cover == null) it.show(html) else cover()?.let { covered -> it.show(html, covered) }
    })
}

@SuppressLint("SetJavaScriptEnabled", "ViewConstructor") // An artifact is an HTML page that runs its own scripts; only built in code, never inflated from XML.
private class ArtifactView(context: Context, id: String, interactive: Boolean, open: (String) -> Unit, gone: () -> Unit) : WebView(context) {
    private var shown: String? = null
    private var cover: PageCover? = null
    /** Never resolves: relative links go nowhere, and the artifact gets an origin to keep its storage under (as on iPhone). */
    private val origin = "${id.lowercase()}.artifact.codync.invalid"
    private val script by lazy { pageScript(context) }

    init {
        // Compose gives the view its size either way, but in one that wraps its content the page's window has no height,
        // and a page as tall as its window (`height: 100%`) collapses.
        layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        settings.javaScriptEnabled = true
        settings.domStorageEnabled = true
        settings.allowFileAccess = false
        settings.allowContentAccess = false
        settings.javaScriptCanOpenWindowsAutomatically = false
        settings.setSupportMultipleWindows(false)
        isVerticalScrollBarEnabled = false
        isHorizontalScrollBarEnabled = false
        // Under the viewer's blurred header the WebView is drawn twice, as itself and into the GlassStage's backdrop.
        // Drawn straight, parts of the page stayed unpainted after a scroll; a software layer squeezed its text. In a
        // hardware layer (one texture, drawn in both places) it paints whole.
        if (interactive) setLayerType(LAYER_TYPE_HARDWARE, null)
        if (!interactive) importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                val url = request.url
                // In-artifact anchors stay; a tapped link leaves for the browser, an artifact sending itself elsewhere goes nowhere.
                if (url.scheme == "about" || url.host == origin) return false
                if (interactive && request.hasGesture() && url.scheme in LINK_SCHEMES) open(url.toString())
                return true
            }

            // What the page was told while it still loaded went nowhere.
            override fun onPageFinished(view: WebView, url: String?) = tellCovered()

            override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                gone()
                return true
            }
        }
    }

    /**
     * Loads `html` unless it's what's shown already: the same version keeps its scroll and state, and only hears how much
     * of its end is `covered` now.
     */
    fun show(html: String, covered: PageCover? = null) {
        val before = cover
        cover = covered
        if (shown === html && before?.top == covered?.top) {
            if (before != covered) tellCovered()
            return
        }
        shown = html
        val page = if (covered == null) html else viewerPage(html, script, covered.top, covered.bottom)
        loadDataWithBaseURL("https://$origin/", page, "text/html", "UTF-8", null)
    }

    private fun tellCovered() {
        cover?.let { postWebMessage(WebMessage(bottomInsetMessage(it.bottom)), Uri.parse("https://$origin")) }
    }
}

private val LINK_SCHEMES = listOf("http", "https", "mailto", "tel")
