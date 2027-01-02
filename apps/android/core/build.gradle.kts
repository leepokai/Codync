plugins {
    alias(libs.plugins.kotlin.jvm)
    alias(libs.plugins.kotlin.serialization)
    `java-test-fixtures`
}

kotlin {
    jvmToolchain(21)
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
        // A Kotlin warning fails the build; a deprecation stays a warning, since its replacement can change behavior (README).
        allWarningsAsErrors.set(true)
        freeCompilerArgs.add("-Xwarning-level=DEPRECATION:warning")
    }
}

java {
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
}

dependencies {
    implementation(libs.coroutines.core)
    implementation(libs.serialization.json)
    implementation(libs.okhttp)
    implementation(libs.bouncycastle)
    implementation(libs.zxing)
    // The computer's side of the channel, played by the tests here and by the app's UI screenshots.
    testFixturesImplementation(libs.coroutines.core)
    testFixturesImplementation(libs.serialization.json)
    testFixturesImplementation(libs.okhttp)
    testImplementation(libs.junit)
    testImplementation(libs.coroutines.test)
    testImplementation(libs.mockwebserver)
}

tasks.test {
    // Consume upstream vectors in place; never copy or regenerate them for Android.
    systemProperty("codync.vectors", rootProject.file("../../docs/reference/fixtures/remote-relay-vectors.json").absolutePath)
    inputs.file(rootProject.file("../../docs/reference/fixtures/remote-relay-vectors.json"))
    // The cases the three apps' new groups agree on.
    systemProperty("codync.groupHome", rootProject.file("../../docs/reference/fixtures/group-home.json").absolutePath)
    inputs.file(rootProject.file("../../docs/reference/fixtures/group-home.json"))
}
