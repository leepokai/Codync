# Bouncy Castle is used through its lightweight APIs; no provider reflection.
-dontwarn javax.naming.**
-dontwarn java.lang.invoke.**

# Vosk binds these native methods by their names through JNA.
-keep class org.vosk.LibVosk { *; }
-keep class com.sun.jna.** { *; }
# JNA creates a NativeMapped pointer argument through its public constructor.
-keepclassmembers class * extends com.sun.jna.PointerType { public <init>(); }
-dontwarn java.awt.**

# libwebrtc's native code finds its Java classes, constructors and fields by name (JNI_OnLoad aborts without them):
# OpenAI Realtime voice and the remote screen. WebRTC 150+ also resolves JNI helpers under org.jni_zero.
-keep class org.webrtc.** { *; }
-keep class org.jni_zero.** { *; }
-dontwarn org.jni_zero.JniZeroJni

# Crash reports (CrashReports.kt) send class, method, file and line names as they are and count
# frames under com.codync as Codync's, with no mapping file: keep those readable, still shrunk and optimized.
-keepattributes SourceFile,LineNumberTable
-keep,allowshrinking,allowoptimization class com.codync.** { *; }

# Glance persists widget class identity to distinguish receivers across upgrades.
# Keep each class/constructor distinct while optimizing its implementation.
-keep,allowoptimization class com.codync.android.** extends androidx.glance.appwidget.GlanceAppWidget {
    public <init>();
}

# play review-ktx references an annotation that ships only with Play services; it is never needed at runtime.
-dontwarn com.google.android.gms.common.annotation.NoNullnessRewrite
