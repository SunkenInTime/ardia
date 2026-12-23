package com.ardia.logins

import com.ardia.sync.LoginConnection
import com.ardia.sync.PasswordKeyWrapper
import com.ardia.sync.SyncedLogin
import com.ardia.sync.SyncedLoginOwner
import com.ardia.sync.SyncedProfile
import com.ardia.sync.core.SyncKeys
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.security.GeneralSecurityException
import java.security.KeyPair
import java.security.KeyPairGenerator
import java.security.PublicKey
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import javax.crypto.Cipher
import org.json.JSONArray

class SoftwareKeyPairs(private val fresh: () -> KeyPair = { generator.generateKeyPair() }) : LoginKeyPairs {
    val pairs = LinkedHashMap<String, KeyPair>()
    val invalidated = HashSet<String>()
    var creatable = true
    var stuck = false
    var unreadable = false
    var unknown = false

    override fun create(activation: String): PublicKey? {
        if (!creatable) return null
        return fresh().also { pairs[activation] = it }.public
    }

    override fun state(activation: String): Readiness = when {
        unknown -> Readiness.UNKNOWN
        activation !in pairs || activation in invalidated -> Readiness.NOT_READY
        else -> Readiness.READY
    }

    override fun decrypter(activation: String): Cipher {
        val pair = pairs[activation] ?: throw GeneralSecurityException("no key pair for $activation")
        if (activation in invalidated) throw GeneralSecurityException("invalidated")
        return Cipher.getInstance(SyncKeys.KEY_WRAP).apply { init(Cipher.DECRYPT_MODE, pair.private, SyncKeys.KEY_WRAP_PARAMETERS) }
    }

    override fun delete(activation: String): Boolean {
        if (stuck) return false
        pairs.remove(activation)
        invalidated.remove(activation)
        return true
    }

    override fun activations(): List<String>? = if (unreadable) null else pairs.keys.toList()

    companion object {
        private val generator = KeyPairGenerator.getInstance("RSA").apply { initialize(2048) }
    }
}

class Crash(step: String) : Error("process died writing $step")

class FaultyFiles(directory: File) : LoginFiles(directory) {
    var crashOn: String? = null
    var failOn: String? = null
    var unreadable = false
    var stuckDelete = false

    @Volatile
    var beforeRead: () -> Unit = {}

    @Volatile
    var beforeDelete: () -> Unit = {}

    override fun writeBytes(target: File, bytes: ByteArray): Boolean {
        if (target.name == crashOn) throw Crash(target.name)
        if (target.name == failOn) return false
        return super.writeBytes(target, bytes)
    }

    override fun readBytes(file: File, most: Long): ByteArray? {
        beforeRead()
        if (unreadable) throw IOException("transient read error")
        return super.readBytes(file, most)
    }

    override fun delete(file: File): Boolean {
        beforeDelete()
        return if (stuckDelete) false else super.delete(file)
    }
}

class Conditions(var on: Boolean = true, var lock: Readiness = Readiness.READY, var capable: Readiness = Readiness.READY) : LoginConditions {
    override fun switchedOn(): Boolean = on

    override fun capable(): Readiness = capable

    override fun lock(): Readiness = lock
}

class Replica(seed: Int = 0) {
    val keys = SyncKeys(ByteArray(32) { (it + seed).toByte() })

    fun login(origin: String, username: String, password: String) = SyncedLogin(origin, username, keys.sealPassword(password, origin, username))

    val wrapper = PasswordKeyWrapper { public, binding -> runCatching { keys.wrapPasswordKey(public, binding) }.getOrNull() }
}

fun owner(id: String, vararg logins: SyncedLogin) = SyncedLoginOwner(id, logins.toList())

fun connection(id: String, transition: Long = 0) = LoginConnection(id, transition)

fun profile(id: String, name: String, owner: String = id) = SyncedProfile(syncId = id, name = name, isDefault = id == "p1", loginsOwner = owner)

fun <T> LoginStore.dispatch(entry: LoginEntry, authorized: Cipher, authorizedFor: String = entry.activation, countEvents: Boolean = true, broken: () -> Unit = {}, deliver: (CharArray) -> T?): T? =
    open(entry, { authorized }, authorizedFor, countEvents, broken)?.let { handOver(it, deliver) }

class Rig(
    val conditions: Conditions = Conditions(),
    val keys: SoftwareKeyPairs = SoftwareKeyPairs(),
    val directory: File = Files.createTempDirectory("logins").toFile(),
    val device: LoginConditions? = null,
) {
    init {
        synchronized(made) { made += directory }
    }

    companion object {
        private val made = LinkedHashSet<File>()

        fun removeAll() {
            val all = synchronized(made) { made.toList().also { made.clear() } }
            all.forEach { it.deleteRecursively() }
        }
    }

    val counted = ArrayList<Pair<String, Int>>()
    val windows = ArrayList<Pair<String, Long?>>()
    var window: Long? = 1L
    var countedUnderLock = false
    val lab = ArrayList<String>()
    var onLab: (String) -> Unit = {}
    val activations = ArrayList<String?>()
    var onActivation: (String?) -> Unit = {}
    var rebuilds = 0
    val rebuildCounts = ArrayList<Boolean>()
    var clock = 1_000_000L
    val replica = Replica()
    val files = FaultyFiles(directory)
    val store: LoginStore = LoginStore(
        files,
        keys,
        device ?: conditions,
        counter = { field, at ->
            countedUnderLock = countedUnderLock || this.store.lockHeld
            counted += field to 1
            windows += field to at
        },
        window = { window },
        lab = {
            lab += it
            onLab(it)
        },
        activationChanged = {
            activations += it
            onActivation(it)
        },
        rebuild = { countEvents ->
            rebuilds += 1
            rebuildCounts += countEvents
        },
        now = { clock },
    )
    val profiles = listOf(profile("p1", "Personal"), profile("p2", "Work"))

    fun view(vararg owners: SyncedLoginOwner, current: Boolean = true, session: LoginConnection = connection("s1"), truncated: Boolean = false, wrapper: PasswordKeyWrapper = replica.wrapper) =
        store.mirror(session, owners.toList(), truncated, profiles, current, wrapper)

    fun offered(origin: String): List<LoginEntry> {
        val parsed = LoginOrigin.parse(origin)!!
        return store.offers(PageOrigin(parsed.host, parsed.port))
    }

    fun authorize(entry: LoginEntry): Cipher = keys.decrypter(entry.activation)

    fun password(entry: LoginEntry, cipher: Cipher = authorize(entry)): String? = store.dispatch(entry, cipher) { String(it) }

    fun fresh(): Rig = Rig(conditions, keys, directory, device)

    fun connect(id: String = "s1"): LoginConnection = LoginConnection(id, store.transition()).also { store.session(it) }

    fun onDisk(): List<String> = directory.list()?.sorted().orEmpty()

    fun fillable(): Boolean = store.count > 0 || onDisk().contains(LoginFiles.STATE)
}

fun holdingTheStore(rig: Rig, body: (letGo: () -> Unit) -> Unit) {
    val inside = CountDownLatch(1)
    val release = CountDownLatch(1)
    val holder = Thread { rig.store.reconcile() }
    rig.files.beforeRead = {
        if (Thread.currentThread() === holder) {
            inside.countDown()
            release.await(20, TimeUnit.SECONDS)
        }
    }
    holder.start()
    try {
        check(inside.await(5, TimeUnit.SECONDS)) { "the store was never held" }
        body {
            release.countDown()
            holder.join()
        }
    } finally {
        release.countDown()
        holder.join()
        rig.files.beforeRead = {}
    }
}

object SharedFixtures {
    fun runNode(arguments: List<String>, input: ByteArray? = null, seconds: Long = 60): String {
        val errors = File.createTempFile("node-errors", ".txt")
        try {
            val process = ProcessBuilder(listOf("node") + arguments).redirectError(errors).start()
            val output = java.io.ByteArrayOutputStream()
            val reader = Thread { runCatching { process.inputStream.copyTo(output) } }.apply { isDaemon = true }
            reader.start()
            runCatching { process.outputStream.use { if (input != null) it.write(input) } }
            if (!process.waitFor(seconds, TimeUnit.SECONDS)) {
                process.destroyForcibly()
                error("node didn't finish within $seconds s")
            }
            reader.join(TimeUnit.SECONDS.toMillis(seconds))
            check(process.exitValue() == 0) { "node failed: " + errors.readText() }
            return output.toByteArray().toString(Charsets.UTF_8)
        } finally {
            errors.delete()
        }
    }

    private fun node(script: String, vararg args: String): String = runNode(listOf("-e", script) + args)

    private val root: File by lazy {
        File(System.getProperty("ardia.syncFixtures") ?: error("ardia.syncFixtures isn't set")).parentFile.parentFile.parentFile.parentFile
    }

    private fun strings(json: String): List<String> = JSONArray(json).let { array -> (0 until array.length()).map { array.getString(it) } }

    val hostile: List<Pair<String, String>> by lazy {
        val module = File(root, "scripts/security/hostile-inputs.mjs")
        val text = node("import(process.argv[1]).then((m) => process.stdout.write(JSON.stringify(m.HOSTILE_STRINGS.map((e) => [e.id, e.value]))))", module.toURI().toString())
        val array = JSONArray(text)
        (0 until array.length()).map { array.getJSONArray(it).let { pair -> pair.getString(0) to pair.getString(1) } }.also { check(it.size > 50) }
    }

    private val origins: Pair<List<String>, List<String>> by lazy {
        val test = File(root, "packages/sync/src/companion/companion.test.ts")
        val script = """
            const fs = require("fs"); const vm = require("vm");
            const text = fs.readFileSync(process.argv[1], "utf8");
            const start = text.indexOf("only an origin a browser would write back unchanged");
            const pick = (name) => {
              const at = text.indexOf("const " + name + " = [", start);
              let depth = 0, i = text.indexOf("[", at);
              const from = i;
              for (; i < text.length; i++) { if (text[i] === "[") depth++; else if (text[i] === "]" && --depth === 0) break; }
              return vm.runInNewContext(text.slice(from, i + 1));
            };
            process.stdout.write(JSON.stringify([pick("fine"), pick("refused")]));
        """.trimIndent()
        val array = JSONArray(node(script, test.absolutePath))
        strings(array.getJSONArray(0).toString()) to strings(array.getJSONArray(1).toString())
    }

    private fun asciiJson(strings: List<String>): String = strings.joinToString(",", "[", "]") { text ->
        text.map { char -> if (char.code in 0x20..0x7e && char != '"' && char != '\\') char.toString() else "\\u%04x".format(char.code) }.joinToString("", "\"", "\"")
    }

    fun companionEscapedBytes(strings: List<String>): List<Int> {
        val logins = File(root, "packages/sync/src/companion/logins.ts")
        val script = "let input = ''; process.stdin.on('data', (d) => (input += d)); process.stdin.on('end', () => import(process.argv[1]).then((m) => process.stdout.write(JSON.stringify(JSON.parse(input).map(m.escapedBytes)))))"
        val text = runNode(listOf("--experimental-strip-types", "--no-warnings", "-e", script, logins.toURI().toString()), asciiJson(strings).toByteArray(Charsets.US_ASCII))
        val array = JSONArray(text)
        return (0 until array.length()).map { array.getInt(it) }
    }

    fun ascii(json: String): String = buildString {
        for (char in json) if (char.code in 0x20..0x7e) append(char) else append("\\u%04x".format(char.code))
    }

    fun companionView(owners: List<String>, logins: Map<String, List<Triple<String, String, String>>>): Pair<List<SyncedLoginOwner>, Boolean> {
        val input = org.json.JSONObject()
        input.put("owners", JSONArray(owners))
        val scopes = org.json.JSONObject()
        for ((owner, list) in logins) {
            val records = org.json.JSONObject()
            for ((o, u, s) in list) records.put("pws:$o\n$u", org.json.JSONObject().put("v", org.json.JSONObject().put("o", o).put("u", u).put("s", s)))
            scopes.put("p:$owner", org.json.JSONObject().put("records", records))
        }
        input.put("scopes", scopes)
        val module = File(root, "packages/sync/src/companion/logins.ts")
        val script = "let input = ''; process.stdin.on('data', (d) => (input += d)); process.stdin.on('end', () => import(process.argv[1]).then((m) => { const { owners, scopes } = JSON.parse(input); process.stdout.write(JSON.stringify(m.viewLogins(owners, scopes))); }))"
        val text = runNode(listOf("--experimental-strip-types", "--no-warnings", "-e", script, module.toURI().toString()), ascii(input.toString()).toByteArray(Charsets.US_ASCII))
        val view = org.json.JSONObject(text)
        val listed = view.getJSONArray("owners")
        val result = (0 until listed.length()).map { i ->
            val entry = listed.getJSONObject(i)
            val rows = entry.getJSONArray("logins")
            SyncedLoginOwner(entry.getString("owner"), (0 until rows.length()).map { j -> rows.getJSONObject(j).let { SyncedLogin(it.getString("origin"), it.getString("username"), it.getString("sealed")) } })
        }
        return result to view.getBoolean("truncated")
    }

    val fineOrigins: List<String> get() = origins.first.also { check(it.size > 5) }
    val refusedOrigins: List<String> get() = origins.second.also { check(it.size > 20) }
}
