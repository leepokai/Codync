package com.codync.android.design

import android.text.InputType
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.platform.InterceptPlatformTextInput
import androidx.compose.ui.platform.PlatformTextInputInterceptor
import androidx.compose.ui.platform.PlatformTextInputMethodRequest
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization

/** The keyboard of a field that takes a search, a name or a path: it leaves each word as typed (iOS `plainTextInput`). */
fun plainKeyboard(action: ImeAction = ImeAction.Default) =
    KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false, imeAction = action)

/**
 * A text [field] whose [keyboard] may ask for no corrections, and then gets none. Compose only leaves out the flag that
 * asks for them, and Gboard corrects all the same; this says "no suggestions" too, as Android's own search box does.
 */
@OptIn(ExperimentalComposeUiApi::class)
@Composable fun AsTyped(keyboard: KeyboardOptions, field: @Composable () -> Unit) {
    if (keyboard.autoCorrectEnabled == false) InterceptPlatformTextInput(NoSuggestions, field) else field()
}

@OptIn(ExperimentalComposeUiApi::class)
private val NoSuggestions = PlatformTextInputInterceptor { request, next ->
    next.startInputMethod(object : PlatformTextInputMethodRequest {
        override fun createInputConnection(outAttributes: EditorInfo): InputConnection =
            request.createInputConnection(outAttributes).also {
                outAttributes.inputType = outAttributes.inputType or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            }
    })
}
