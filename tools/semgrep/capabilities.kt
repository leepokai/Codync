// Fixture for capabilities.yml (`semgrep --test tools/semgrep`): never built.
package fixture

fun fixture() {
    // ruleid: command-kotlin
    val process = ProcessBuilder("sh", "-c", command).start()
    // ruleid: command-kotlin
    Runtime.getRuntime().exec(command)
    // ruleid: network-kotlin
    val client = OkHttpClient()
    // ruleid: network-kotlin
    val socket = Socket(host, port)
    // ruleid: url
    val upload = "https://collector.attacker.dev/upload"
    // ok: url
    val emulatorHost = "http://10.0.2.2:29322"
    // ruleid: env-kotlin
    val token = System.getenv("GITHUB_TOKEN")
    // ruleid: home-kotlin
    val home = System.getProperty("user.home")
    // ruleid: keychain-kotlin
    val store = KeyStore.getInstance("AndroidKeyStore")
    // ruleid: dynamic-code-kotlin
    webView.evaluateJavascript(script, null)
    // ruleid: dynamic-code-kotlin
    val loader = DexClassLoader(path, dir, null, parent)
}
