pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

// On a Mac Android is built in cloud CI (tools/android-here.mjs, which refuses the emulator the same way). Android Studio,
// which someone opened to look, still syncs and builds.
val onMac = System.getProperty("os.name").startsWith("Mac")
val inStudio = listOf("idea.active", "idea.sync.active", "android.injected.invoked.from.ide").any { providers.gradleProperty(it).orNull == "true" || System.getProperty(it) == "true" }
if (onMac && !inStudio && listOf("CI", "CODYNC_ANDROID_HERE").all { System.getenv(it).isNullOrBlank() }) {
    throw GradleException(
        "Gradle doesn't run on a Mac: Android is built and tested in cloud CI. Commit, push, and run `node tools/android-cloud.mjs --gradle all`, " +
            "or --gradle '<tasks>' (docs/guides/test-stack/android-in-the-cloud.md). Only when the maintainer asked for a build on this Mac, or the " +
            "cloud can't show the fault: CODYNC_ANDROID_HERE='<which of the two, and why>' before the command.",
    )
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
        // Only here: asked first, Maven Central answering CI's runners with HTTP 429 failed the build before Gradle
        // got to this repository.
        exclusiveContent {
            forRepository {
                ivy {
                    name = "VoskModels"
                    url = uri("https://alphacephei.com/vosk/models")
                    patternLayout { artifact("[artifact]-[revision].[ext]") }
                    metadataSources { artifact() }
                }
            }
            filter { includeGroup("com.alphacephei.models") }
        }
    }
}

rootProject.name = "CodyncAndroid"
include(":app", ":core", ":design")
