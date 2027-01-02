package com.codync.android

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri

/**
 * Opens a sign-in's page in the phone's browser itself, never in an app that takes its site's links: GitHub's own app
 * is registered for all of github.com, where its connector's sign-in and some agents' are (#1900). A phone whose
 * browser doesn't answer to that opens [url] as any link.
 */
internal fun Context.openInBrowser(url: Uri) {
    val page = Intent(Intent.ACTION_VIEW, url).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    try { startActivity(browserOnly(page)) }
    catch (_: ActivityNotFoundException) { startActivity(page) }
}

/** [page] for browsers alone: only they answer to a web address of no particular site. */
internal fun browserOnly(page: Intent): Intent = Intent(page).apply {
    selector = Intent(Intent.ACTION_VIEW, Uri.fromParts("http", "", null)).addCategory(Intent.CATEGORY_BROWSABLE)
}
