import groovy.json.JsonSlurper
import java.security.MessageDigest
import java.time.Duration
import java.util.zip.ZipFile
import java.util.Properties
import javax.xml.parsers.DocumentBuilderFactory
import org.w3c.dom.Element

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.serialization)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.google.services) apply false
    alias(libs.plugins.detekt)
}

// The screens' UI rules from CLAUDE.md as checks (config/detekt.yml).
detekt {
    config.setFrom(rootProject.file("config/detekt.yml"))
    buildUponDefaultConfig = false
    source.setFrom("src/main/kotlin")
}

// -PuiScreenshots=<folder> draws the app's screens there in place of the unit tests (tools/ui-screenshots/android.mjs). What
// a computer's own settings or the next release would change in the app is then the same everywhere.
val uiScreenshots = providers.gradleProperty("uiScreenshots").orNull

// Private deployments opt in as one tuple; never silently mix account providers.
val deployment = Properties().apply {
    val local = rootProject.file("codync.local.properties")
    if (local.exists() && uiScreenshots == null) local.inputStream().use(::load)
}
fun deploymentValue(name: String): String? = providers.gradleProperty(name).orNull ?: deployment.getProperty(name)
val accountOverrides = listOf("codyncCloudUrl", "codyncClerkPublishableKey", "codyncPushRelayUrl")
check(accountOverrides.none { deploymentValue(it) != null } || accountOverrides.all { deploymentValue(it) != null }) {
    "Override cloud, Clerk and push relay together in codync.local.properties or Gradle properties."
}
fun accountValue(variant: String, key: String): String {
    val plist = rootProject.file("../shared/Config/$variant.plist").readText()
    return requireNotNull(Regex("<key>$key</key>\\s*<string>([^<]*)</string>").find(plist)?.groupValues?.get(1)) {
        "Missing $key in the shared $variant account configuration."
    }
}
val upstreamRelay = rootProject.file("../ios/Kit/Sources/CodyncKit/Client/SharedStore.swift").readLines()
    .first { it.contains("static let relayURL =") }.substringAfter('"').substringBefore('"')
val firebaseConfig = deploymentValue("codyncGoogleServicesFile")?.takeIf(String::isNotBlank)?.let(::file)
check(firebaseConfig == null || firebaseConfig.isFile) { "The configured Firebase file does not exist." }
if (firebaseConfig != null) apply(plugin = "com.google.gms.google-services")

val productVersion = if (uiScreenshots != null) "9.0.0" else rootProject.file("../project.yml").readLines()
    .first { it.trimStart().startsWith("MARKETING_VERSION:") }
    .substringAfter(':').trim()
// Play needs a rising integer per upload; deriving it from the version needs no counter, and
// tools/play-submit.py reads a track's version back from it.
val productVersionCode = productVersion.split('.').map(String::toInt)
    .let { (major, minor, patch) -> major * 1_000_000 + minor * 1_000 + patch }
// Play upload key (Google re-signs with the app signing key); without it release artifacts stay unsigned.
val uploadKeystore = deploymentValue("codyncUploadKeystore")?.takeIf(String::isNotBlank)?.let(::file)
check(uploadKeystore == null || uploadKeystore.isFile) { "The configured upload keystore does not exist." }
// Explicit, emulator-only R8 acceptance, signed with the debug key.
val releaseTests = providers.gradleProperty("codyncReleaseTests").map(String::toBoolean).getOrElse(false)

val voiceModel = configurations.create("voiceModel") {
    isCanBeConsumed = false
    isCanBeResolved = true
}
val voiceAssets = layout.buildDirectory.dir("generated/voiceAssets")
@CacheableTask
abstract class VoiceModelAssets : DefaultTask() {
    @get:InputFiles @get:PathSensitive(PathSensitivity.NONE) abstract val archives: ConfigurableFileCollection
    @get:Input abstract val expectedHash: Property<String>
    @get:OutputDirectory abstract val assetDirectory: DirectoryProperty
    @TaskAction fun generate() {
        val archive = archives.singleFile
        val digest = MessageDigest.getInstance("SHA-256")
        archive.inputStream().use { input ->
            val buffer = ByteArray(1024 * 1024)
            while (true) { val count = input.read(buffer); if (count < 0) break; digest.update(buffer, 0, count) }
        }
        check(digest.digest().joinToString("") { "%02x".format(it) } == expectedHash.get()) {
            "The pinned offline voice model's integrity check failed."
        }
        val root = assetDirectory.get().asFile
        root.deleteRecursively()
        val destination = root.resolve("voice").toPath().normalize()
        ZipFile(archive).use { zip ->
            for (entry in zip.entries()) {
                val output = destination.resolve(entry.name).normalize()
                check(output.startsWith(destination)) { "Invalid voice model archive path." }
                if (entry.isDirectory) output.toFile().mkdirs()
                else {
                    output.parent.toFile().mkdirs()
                    zip.getInputStream(entry).use { input -> output.toFile().outputStream().use { input.copyTo(it) } }
                }
            }
        }
    }
}
val prepareVoiceModel = tasks.register<VoiceModelAssets>("prepareVoiceModel") {
    archives.from(voiceModel)
    expectedHash.set("30f26242c4eb449f948e42cb302dd7a686cb29a3423a8367f99ff41780942498")
    assetDirectory.set(voiceAssets)
}

/** The interface's phrases in every language, shared by all the clients (docs/guides/localization.md). */
val languages = rootProject.file("../ios/Kit/Sources/CodyncKit/Resources/Languages")
/** Android reads `res/values/strings.xml` by itself, in the phone's language: writes that file for each catalog's. */
@CacheableTask
abstract class TranslatedStrings : DefaultTask() {
    @get:InputFile @get:PathSensitive(PathSensitivity.NONE) abstract val strings: RegularFileProperty
    @get:InputDirectory @get:PathSensitive(PathSensitivity.RELATIVE) abstract val catalogs: DirectoryProperty
    @get:OutputDirectory abstract val resDirectory: DirectoryProperty
    @TaskAction fun generate() {
        val nodes = DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(strings.get().asFile).getElementsByTagName("string")
        val phrases = (0 until nodes.length).map { nodes.item(it) as Element }.associate { it.getAttribute("name") to it.textContent }
        val root = resDirectory.get().asFile
        root.deleteRecursively()
        catalogs.get().asFile.listFiles { file -> file.extension == "json" }.orEmpty().forEach { catalog ->
            val translations = JsonSlurper().parse(catalog) as Map<*, *>
            val lines = phrases.map { (name, phrase) ->
                val text = checkNotNull(translations[phrase]) { "${catalog.name} has no \"$phrase\", which is in res/values/strings.xml." }
                val escaped = text.toString().replace("&", "&amp;").replace("<", "&lt;").replace(Regex("""["'\\]"""), """\\$0""")
                "    <string name=\"$name\">$escaped</string>\n"
            }
            // `pt-BR` serves every Portuguese, as in the app.
            val folder = root.resolve("values-b+" + catalog.nameWithoutExtension.removeSuffix("-BR").replace('-', '+')).apply { mkdirs() }
            folder.resolve("strings.xml").writeText(lines.joinToString("", "<resources>\n", "</resources>\n"))
        }
    }
}
val translateStrings = tasks.register<TranslatedStrings>("translateStrings") {
    strings.set(file("src/main/res/values/strings.xml"))
    catalogs.set(languages)
}

fun javaString(value: String): String = "\"" + value.replace("\\", "\\\\").replace("\"", "\\\"")
    .replace("\n", "\\n").replace("\r", "\\r").replace("\t", "\\t") + "\""

android {
    namespace = "com.codync.android"
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }
    defaultConfig {
        applicationId = deploymentValue("codyncApplicationId") ?: "com.pokai.Codync.android"
        minSdk = 29
        targetSdk = 36
        versionCode = productVersionCode
        versionName = productVersion
        testInstrumentationRunner = if (releaseTests) "com.codync.android.VoiceReleaseRunner" else "androidx.test.runner.AndroidJUnitRunner"
        buildConfigField("String", "PUSH_RELAY_URL", javaString(deploymentValue("codyncPushRelayUrl") ?: upstreamRelay))
        buildConfigField("boolean", "PUSH_CONFIGURED", (firebaseConfig != null || uiScreenshots != null).toString())
    }
    if (uploadKeystore != null) signingConfigs.create("upload") {
        storeFile = uploadKeystore
        storePassword = requireNotNull(deploymentValue("codyncUploadKeystorePassword")) { "Set codyncUploadKeystorePassword." }
        keyAlias = "upload"
        keyPassword = storePassword
    }
    buildTypes {
        debug {
            applicationIdSuffix = ".dev"
            versionNameSuffix = "-dev"
            resValue("string", "app_name", deploymentValue("codyncAppName") ?: "Codync Dev")
            manifestPlaceholders["urlScheme"] = "codync-dev"
            buildConfigField("String", "URL_SCHEME", "\"codync-dev\"")
            buildConfigField("String", "CLOUD_URL", javaString(deploymentValue("codyncCloudUrl") ?: accountValue("dev", "cloudURL")))
            buildConfigField("String", "CLERK_PUBLISHABLE_KEY", javaString(deploymentValue("codyncClerkPublishableKey") ?: accountValue("dev", "clerkPublishableKey")))
        }
        release {
            resValue("string", "app_name", deploymentValue("codyncAppName") ?: "Codync")
            manifestPlaceholders["urlScheme"] = "codync"
            buildConfigField("String", "URL_SCHEME", "\"codync\"")
            buildConfigField("String", "CLOUD_URL", javaString(deploymentValue("codyncCloudUrl") ?: accountValue("main", "cloudURL")))
            buildConfigField("String", "CLERK_PUBLISHABLE_KEY", javaString(deploymentValue("codyncClerkPublishableKey") ?: accountValue("main", "clerkPublishableKey")))
            isMinifyEnabled = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.findByName("upload")
        }
        create("releaseAcceptance") {
            initWith(getByName("release"))
            applicationIdSuffix = ".dev"
            versionNameSuffix = "-r8-test"
            signingConfig = signingConfigs.getByName("debug")
            matchingFallbacks += "release"
            proguardFiles("release-acceptance.pro")
        }
    }
    if (releaseTests) testBuildType = "releaseAcceptance"
    buildFeatures.compose = true
    buildFeatures.buildConfig = true
    buildFeatures.resValues = true
    sourceSets.getByName("main").assets.directories.add(languages.path)
    sourceSets.getByName("main").assets.directories.add(rootProject.file("../ios/Kit/Sources/CodyncUI/Resources/Announcements").path)
    sourceSets.getByName("main").assets.directories.add(rootProject.file("../ios/Kit/Sources/CodyncUI/Resources/ArtifactPage").path)
    sourceSets.getByName("androidTest").assets.directories.add(rootProject.file("../../docs/reference/fixtures").path)
    compileOptions {
        isCoreLibraryDesugaringEnabled = true
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}
androidComponents.beforeVariants(androidComponents.selector().withBuildType("releaseAcceptance")) { it.enable = releaseTests }
androidComponents.onVariants { variant ->
    variant.sources.assets?.addGeneratedSourceDirectory(prepareVoiceModel) { task -> task.assetDirectory }
    variant.sources.res?.addGeneratedSourceDirectory(translateStrings) { task -> task.resDirectory }
}
afterEvaluate {
    if (firebaseConfig != null) tasks.withType<com.google.gms.googleservices.GoogleServicesTask>().configureEach {
        googleServicesJsonFiles.set(listOf(firebaseConfig))
    }
}
// The bare-address cases every client's renderer checks (MarkdownLinkTest).
android.testOptions.unitTests.all {
    it.systemProperty("codync.bareLinks", rootProject.file("../../docs/reference/fixtures/bare-links.json").absolutePath)
}
kotlin.compilerOptions {
    jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
    // A Kotlin warning fails the build; a deprecation stays a warning, since its replacement can change behavior (README).
    allWarningsAsErrors.set(true)
    freeCompilerArgs.add("-Xwarning-level=DEPRECATION:warning")
}

// The Android the pictures are drawn with. Robolectric would fetch it itself, past Gradle's cache and mirror.
val robolectricSdk = configurations.create("robolectricSdk") { isCanBeConsumed = false }
android.testOptions.unitTests.isIncludeAndroidResources = uiScreenshots != null
android.testOptions.unitTests.all { test ->
    val pictures = "com/codync/android/screenshots/**"
    if (uiScreenshots == null) test.exclude(pictures) else {
        test.include(pictures)
        test.outputs.upToDateWhen { false }
        test.outputs.doNotCacheIf("The pictures aren't Gradle's own output") { true }
        test.testLogging.exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL
        test.systemProperty("codync.uiScreenshots", rootProject.file(uiScreenshots).absolutePath)
        // -PtextFit measures the texts of the same screens instead, on the story as it is (story) or in long words (long).
        test.systemProperty("codync.textFit", providers.gradleProperty("textFit").getOrElse(""))
        test.systemProperty("codync.uiStory", rootProject.file("../../docs/reference/fixtures/ui-story.json").absolutePath)
        val sdk = robolectricSdk.incoming.files
        test.inputs.files(sdk)
        test.jvmArgumentProviders.add(CommandLineArgumentProvider { listOf("-Drobolectric.dependency.dir=${sdk.singleFile.parent}") })
        test.systemProperty("robolectric.offline", "true")
        // Blur, lens and shadow as the phone's graphics chip draws them; without it they are missing.
        test.systemProperty("robolectric.pixelCopyRenderMode", "hardware")
        // The app brings its own Conscrypt, for Android; Robolectric's needs a native library of its own.
        test.systemProperty("robolectric.conscryptMode", "OFF")
        // No name resolves: a picture that came from the network would not be the same twice.
        test.systemProperty("jdk.net.hosts.file", "/dev/null")
        // A process a class: nothing one screen leaves behind reaches another class's.
        test.forkEvery = 1
        // A runner's four processors are its own; a Mac's are shared with whoever else works on it.
        test.maxParallelForks = if (providers.environmentVariable("CI").isPresent) 4 else 2
        test.maxHeapSize = "1500m"
        // A screen that never comes to rest ends the run instead of holding it.
        test.timeout = Duration.ofMinutes(20)
    }
}

dependencies {
    add(voiceModel.name, "com.alphacephei.models:vosk-model-small-en-us:0.15@zip")
    implementation(libs.vosk) { exclude(group = "net.java.dev.jna", module = "jna") }
    implementation("net.java.dev.jna:jna:${libs.versions.jna.get()}@aar")
    coreLibraryDesugaring(libs.desugar)
    implementation(libs.conscrypt)
    implementation(libs.commonmark)
    implementation(libs.commonmark.tables)
    implementation(libs.commonmark.strikethrough)
    implementation(libs.commonmark.autolink)
    implementation(libs.coil.compose)
    implementation(libs.coil.network)
    implementation(libs.clerk)
    implementation(platform(libs.firebase.bom))
    implementation(libs.firebase.messaging)
    implementation(libs.work)
    // What Google Play has for this app (the update notice) and its in-app review window.
    implementation(libs.play.app.update)
    implementation(libs.play.review)
    implementation(libs.glance)
    // Remote screen video and OpenAI Realtime voice, as the iPhone app's WebRTC.
    implementation(libs.webrtc)
    implementation(libs.camera.core)
    implementation(libs.camera.camera2)
    implementation(libs.camera.lifecycle)
    implementation(libs.camera.view)
    implementation(project(":core"))
    implementation(project(":design"))
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.foundation)
    implementation(libs.compose.material3)
    implementation(libs.activity.compose)
    implementation(libs.lifecycle.compose)
    implementation(libs.lifecycle.viewmodel)
    implementation(libs.coroutines.android)
    implementation(libs.serialization.json)
    debugImplementation(libs.compose.tooling)
    debugImplementation(libs.compose.test.manifest)
    testImplementation(libs.junit)
    testImplementation(libs.coroutines.test)
    // The pictures of the app's screens (-PuiScreenshots).
    testImplementation(libs.robolectric)
    add(robolectricSdk.name, libs.robolectric.sdk)
    testImplementation(platform(libs.compose.bom))
    testImplementation(libs.compose.test)
    testImplementation(libs.androidx.test.junit)
    testImplementation(libs.work.testing)
    testImplementation(testFixtures(project(":core")))
    androidTestImplementation(platform(libs.compose.bom))
    androidTestImplementation(libs.compose.test)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.junit)
    androidTestImplementation(libs.mockwebserver)
}

// Probe only: whole stack traces and what the tests print.
tasks.withType<Test>().configureEach {
    testLogging.exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL
    testLogging.showStandardStreams = true
}
