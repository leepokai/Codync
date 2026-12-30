pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

// Android is built in cloud CI, whatever computer a change is made on (tools/android-here.mjs, which refuses the emulator
// the same way). Android Studio, which someone opened to look, still syncs and builds. Dependabot, which runs `gradlew
// wrapper` when it updates Gradle, sets GITHUB_ACTIONS but not CI.
val inStudio = listOf("idea.active", "idea.sync.active", "android.injected.invoked.from.ide").any { providers.gradleProperty(it).orNull == "true" || System.getProperty(it) == "true" }
if (!inStudio && listOf("CI", "GITHUB_ACTIONS", "CODYNC_ANDROID_HERE").all { System.getenv(it).isNullOrBlank() }) {
    throw GradleException(
        "Gradle doesn't run here: cloud CI builds and tests Android, whatever computer a change is made on. Commit, push, and run " +
            "`node tools/cloud-tests.mjs --gradle all`, or --gradle '<tasks>' (docs/guides/test-stack/in-the-cloud.md). Only when the " +
            "maintainer asked for a build on this computer, the cloud can't show the fault, or you may not start its runs (a fork, whose " +
            "pull request CI tests by itself): CODYNC_ANDROID_HERE='<which of these, and why>' before the command.",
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
