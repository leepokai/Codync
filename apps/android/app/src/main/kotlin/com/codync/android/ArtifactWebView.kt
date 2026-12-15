package com.codync.android

import android.annotation.SuppressLint
import android.content.Context
import android.view.View
import android.webkit.RenderProcessGoneDetail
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

/**
 * Artifact `id`'s HTML in a web view of its own: scripts on, no bridge into the app, no files, and an origin of its own,
 * so what it keeps (a tracker's ticks) stays its own. In the viewer (`interactive`) a link the user taps opens in the
 * system browser; the card's preview follows none and is hidden from TalkBack. `gone`: the artifact crashed its renderer,
 * so this view can't be used again and the caller drops it.
 */
@Composable internal fun ArtifactWebView(id: String, html: String, interactive: Boolean, gone: () -> Unit, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val links = LocalUriHandler.current
    val onGone by rememberUpdatedState(gone)
    val view = remember(id) { ArtifactView(context, id, interactive, { url -> runCatching { links.openUri(url) } }) { onGone() } }
    AndroidView({ view }, modifier, onRelease = ArtifactView::destroy, update = { it.show(html) })
}

@SuppressLint("SetJavaScriptEnabled", "ViewConstructor") // An artifact is an HTML page that runs its own scripts; only built in code, never inflated from XML.
private class ArtifactView(context: Context, id: String, interactive: Boolean, open: (String) -> Unit, gone: () -> Unit) : WebView(context) {
    private var shown: String? = null
    /** Never resolves: relative links go nowhere, and the artifact gets an origin to keep its storage under (as on iPhone). */
    private val origin = "${id.lowercase()}.artifact.codync.invalid"

    init {
        settings.javaScriptEnabled = true
        settings.domStorageEnabled = true
        settings.allowFileAccess = false
        settings.allowContentAccess = false
        settings.javaScriptCanOpenWindowsAutomatically = false
        settings.setSupportMultipleWindows(false)
        isVerticalScrollBarEnabled = false
        isHorizontalScrollBarEnabled = false
        // Drawn twice, as itself and into a GlassStage's backdrop (the viewer's header blur, the chat's edges): a
        // hardware-drawn WebView paints one of the two only and goes blank as it scrolls; a software layer draws in both.
        setLayerType(LAYER_TYPE_SOFTWARE, null)
        if (!interactive) importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                val url = request.url
                // In-artifact anchors stay; a tapped link leaves for the browser, an artifact sending itself elsewhere goes nowhere.
                if (url.scheme == "about" || url.host == origin) return false
                if (interactive && request.hasGesture() && url.scheme in LINK_SCHEMES) open(url.toString())
                return true
            }

            override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                gone()
                return true
            }
        }
    }

    /** Loads `html` unless it's what's shown already (the same version keeps its scroll and state). */
    fun show(html: String) {
        if (shown === html) return
        shown = html
        loadDataWithBaseURL("https://$origin/", html, "text/html", "UTF-8", null)
    }
}

/** A doctype and the space before it: a style put before it would drop the page into quirks mode. */
private val DOCTYPE = Regex("^\\uFEFF?\\s*<!doctype[^>]*>", RegexOption.IGNORE_CASE)

/**
 * The viewer's copy of an artifact's HTML (the desktop's `underViewerHeader`): the page starts [inset] CSS pixels (dp)
 * down, below the header it runs under, so its top shows at rest and scrolls under the header's blur. The style goes
 * after the doctype, which keeps the page's rendering mode; what is shared stays as it was.
 */
internal fun underViewerHeader(html: String, inset: Float): String {
    val px = "${inset.toInt()}px"
    val doctype = DOCTYPE.find(html)?.value.orEmpty()
    return doctype + "<style>html{margin-top:$px!important;scroll-padding-top:$px}</style>" + html.substring(doctype.length)
}

private val LINK_SCHEMES = listOf("http", "https", "mailto", "tel")
