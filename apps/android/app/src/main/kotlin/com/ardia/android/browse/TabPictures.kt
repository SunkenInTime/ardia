package com.ardia.android.browse

import android.content.ComponentCallbacks2
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.LruCache
import android.view.View
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.asImageBitmap
import com.ardia.browser.ImageTrim
import com.ardia.browser.Page
import com.ardia.mobile.Tabs
import kotlin.math.sqrt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong

class TabPictures(context: Context) {
    private val shelf = PictureShelf(File(context.filesDir, "pictures").apply { mkdirs() })
    private val memory = object : LruCache<String, ImageBitmap>(MEMORY_BYTES) {
        override fun sizeOf(key: String, value: ImageBitmap) =
            value.asAndroidBitmap().allocationByteCount.coerceAtLeast(1)
    }
    private val images = ImageTrim(memory::evictAll)
    internal val imageGeneration: Long get() = images.generation

    fun trimImages(level: Int) = images.trim(level)

    fun trimPrivate(level: Int) {
        if (isShortOfMemory(level)) shelf.forgetAllHeld()
    }

    private val publication = PicturePublication(images)
    val revision = publication.revision

    fun cached(id: String): ImageBitmap? = memory.get(id)

    suspend fun load(id: String, file: String?): ImageBitmap? {
        val observed = revision.value
        memory.get(id)?.let { return it }
        val read = shelf.reader(id, file) ?: return null
        val started = images.generation
        return withContext(Dispatchers.IO) {
            val options = BitmapFactory.Options().apply {
                inPreferredConfig = Bitmap.Config.RGB_565
            }
            val bytes = read() ?: return@withContext null
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)?.asImageBitmap()?.also { image ->
                publication.decoded(started, observed) { if (memory.get(id) == null) memory.put(id, image) }
            }
        }
    }

    private val ioScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val generations = ConcurrentHashMap<String, Long>()
    private val nextGeneration = AtomicLong(0L)
    private val privateIds: MutableSet<String> = ConcurrentHashMap.newKeySet()

    internal class Showing(val started: Long, val saves: Long?, val turn: Long)

    private val turns = ConcurrentHashMap<String, Long>()

    internal fun willShow(id: String, isPrivate: Boolean): Showing {
        if (isPrivate) privateIds.add(id)
        val turn = nextGeneration.incrementAndGet()
        turns[id] = turn
        return Showing(images.generation, generations[id], turn)
    }

    internal fun show(id: String, bitmap: Bitmap, showing: Showing) =
        publication.show(showing.started, isNewest = { turns[id] == showing.turn && generations[id] == showing.saves }) {
            memory.put(id, bitmap.asImageBitmap())
        }

    fun clears(): Long = shelf.clears()

    suspend fun save(id: String, bitmap: Bitmap, started: Long, clears: Long, isPrivate: Boolean): String? {
        if (isPrivate && clears != shelf.clears()) return null
        val gen = nextGeneration.incrementAndGet()
        generations[id] = gen
        if (isPrivate) privateIds.add(id)
        val name = publication.save(
            started,
            cache = { memory.put(id, bitmap.asImageBitmap()) },
            invalidate = { if (generations[id] == gen) memory.remove(id) },
        ) {
            withContext(Dispatchers.IO) {
                shelf.keep(id, isPrivate, clears, { generations[id] == gen }) { out -> bitmap.compress(Bitmap.CompressFormat.WEBP_LOSSY, QUALITY, out) }
            }
        }
        return name.takeUnless { isPrivate }
    }

    suspend fun clear(): Boolean {
        generations.clear()
        turns.clear()
        publication.publish { trimImages(ComponentCallbacks2.TRIM_MEMORY_COMPLETE) }
        return withContext(Dispatchers.IO) { shelf.clear() }
    }

    fun forget(id: String) {
        val gen = nextGeneration.incrementAndGet()
        generations[id] = gen
        turns.remove(id)
        privateIds.remove(id)
        shelf.forgetHeld(id)
        publication.publish { memory.remove(id) }
        ioScope.launch {
            if (generations[id] == gen) shelf.deleteFile(id)
        }
    }

    fun forgetPrivate() {
        shelf.forgetAllHeld()
        privateIds.toList().forEach(::forget)
    }

    suspend fun deleteUnowned(tabs: Tabs) {
        withContext(Dispatchers.IO) {
            runCatching { shelf.deleteUnowned { PictureShelf.namesOf(tabs::snapshot) { cursor, size -> tabs.archivePage(cursor, "", null, size) } } }
        }
    }

    companion object {
        private const val MEMORY_BYTES = 48 * 1024 * 1024
        private const val BYTES_PER_PIXEL = 4
        private const val DECK_PICTURES = 12
        private const val PIXELS_PER_PICTURE = MEMORY_BYTES / BYTES_PER_PIXEL / DECK_PICTURES
        private const val QUALITY = 80

        @Suppress("DEPRECATION")
        internal fun isShortOfMemory(level: Int) =
            level == ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL || level >= ComponentCallbacks2.TRIM_MEMORY_COMPLETE

        internal fun captureWidth(view: View?): Int {
            if (view == null || minOf(view.width, view.height) < 600f * view.resources.displayMetrics.density) return Page.SNAPSHOT_WIDTH
            val targetWidth = (view.width * 0.7f).toInt().coerceIn(Page.SNAPSHOT_WIDTH, 1600)
            val pixelsBeforeRounding = PIXELS_PER_PICTURE - targetWidth
            val budgetWidth = sqrt(pixelsBeforeRounding * view.width.toDouble() / view.height).toInt()
            return minOf(targetWidth, budgetWidth)
        }
    }
}
