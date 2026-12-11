pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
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
