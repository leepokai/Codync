/// Which of Apple's recognizers hears the words. The raw values are the names analytics and the Mac's speech helper use.
public enum SpeechEngine: String, Sendable {
    /// `SpeechTranscriber`: the newest model, for the languages and devices it has.
    case speechTranscriber = "speech_transcriber"
    /// `DictationTranscriber`: the system dictation's models, for the languages `SpeechTranscriber` lacks.
    case dictationTranscriber = "dictation_transcriber"
    /// `SFSpeechRecognizer`: before macOS 26, and for what a Mac with Intel can't hear with the others (the Mac's speech
    /// helper brings it).
    case speechRecognizer = "speech_recognizer"
}

/// Why on-device speech couldn't start, or gave up. The raw values are the names analytics and the Mac's speech helper use.
public enum SpeechFailure: String, Error, Sendable {
    /// The user doesn't let the app use the microphone.
    case microphoneAccess = "microphone_access"
    /// There's no microphone to use right now.
    case microphone
    /// No recognizer here has the language.
    case language
    /// The language's model isn't here yet, and there's no internet to get it.
    case offline
    /// The language's model couldn't be downloaded.
    case download
    /// Recognition kept stopping right after it started.
    case recognition
    #if os(macOS)
    /// `speechRecognizer` asks for it: the user doesn't let the app use Speech Recognition.
    case speechAccess = "speech_access"
    /// `speechRecognizer` needs one of them: Siri and Dictation are both off.
    case dictationOff = "dictation_off"
    #endif
}
