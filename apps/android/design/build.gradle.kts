plugins {
    alias(libs.plugins.android.library)
    alias(libs.plugins.kotlin.compose)
}

android {
    namespace = "com.codync.android.design"
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }
    defaultConfig.minSdk = 29
    buildFeatures.compose = true
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}
android.testOptions.unitTests.all {
    it.systemProperty("codync.orbs", rootProject.file("../ios/Kit/Tests/CodyncKitTests/Fixtures/thinking-orb-frames.json").absolutePath)
}
kotlin.compilerOptions {
    jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
    // A Kotlin warning fails the build; a deprecation stays a warning, since its replacement can change behavior (README).
    allWarningsAsErrors.set(true)
    freeCompilerArgs.add("-Xwarning-level=DEPRECATION:warning")
}

dependencies {
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.foundation)
    implementation(libs.compose.material3)
    implementation(libs.lifecycle.compose)
    implementation(libs.activity.compose)
    api(libs.backdrop)
    testImplementation(libs.junit)
    testImplementation(libs.serialization.json)
    api(libs.kyant.shapes)
}
