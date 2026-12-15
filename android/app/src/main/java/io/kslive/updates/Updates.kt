package io.kslive.updates

import android.app.Application
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import androidx.compose.runtime.*
import androidx.core.content.FileProvider
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.*
import java.io.File
import java.security.MessageDigest

class UpdateFiles : FileProvider()

internal data class BuildIdentity(val id:String,val name:String,val code:Long,
                                  val signers:Set<String>,val debug:Boolean)
internal fun mayUpdate(here:BuildIdentity, candidate:BuildIdentity, advertised:Version):Boolean {
    val current=Version.parse(here.name) ?: return false
    return !candidate.debug && !here.debug && here.id==candidate.id &&
        candidate.code>here.code && candidate.name==advertised.toString() && advertised>current &&
        here.signers.isNotEmpty() && candidate.signers==here.signers
}
internal fun identity(p:PackageInfo):BuildIdentity {
    val certs=checkNotNull(p.signingInfo).apkContentsSigners.map {
        MessageDigest.getInstance("SHA-256").digest(it.toByteArray()).hex()
    }.toSet()
    return BuildIdentity(p.packageName,p.versionName.orEmpty(),p.longVersionCode,certs,
        (checkNotNull(p.applicationInfo).flags and ApplicationInfo.FLAG_DEBUGGABLE)!=0)
}
@Suppress("DEPRECATION")
internal fun verifyArchive(context:Context, file:File, version:Version) {
    val pm=context.packageManager
    val current=identity(pm.getPackageInfo(context.packageName,PackageManager.GET_SIGNING_CERTIFICATES))
    val offered=identity(checkNotNull(pm.getPackageArchiveInfo(file.absolutePath,PackageManager.GET_SIGNING_CERTIFICATES)))
    require(mayUpdate(current,offered,version))
}

class Updates(app:Application): AndroidViewModel(app) {
    private val feed = ReleaseFeed()
    private val preferences=app.getSharedPreferences("updates.android",Context.MODE_PRIVATE)
    @Suppress("DEPRECATION")
    val version=app.packageManager.getPackageInfo(app.packageName,0).versionName.orEmpty()
    internal var available by mutableStateOf<Release?>(null); private set
    var dialog by mutableStateOf(false)
    var automatic by mutableStateOf(preferences.getBoolean("auto",true)); private set
    var checking by mutableStateOf(false); private set
    var percent by mutableIntStateOf(-1); private set
    var status by mutableStateOf<String?>(null)
    val busy get() = checking || percent>=0
    private val directory get()=File(getApplication<Application>().cacheDir,"updates")
    private val target get()=File(directory,"install.apk")
    private val staged get()=File(directory,"install.part")
    private var prepared:Release?=null
    private var checkAfter=0L
    private val appContext get()=getApplication<Application>()
    val ready get() = prepared!=null && prepared==available && target.isFile
    val needsPermission get() = !appContext.packageManager.canRequestPackageInstalls()
    val permissionIntent get() = Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
        Uri.parse("package:${appContext.packageName}"))

    init {
        viewModelScope.launch(Dispatchers.IO) {
            if (directory.exists()) {
                staged.delete()
                if (target.isFile && target.lastModified()<System.currentTimeMillis()-86_400_000L)
                    target.delete()
            }
        }
    }
    fun changeAutomatic(yes:Boolean) {
        automatic=yes
        preferences.edit().putBoolean("auto",yes).apply()
    }
    fun check(manual:Boolean) {
        val installed=Version.parse(version) ?: return
        val now=System.currentTimeMillis()
        val last=preferences.getLong("success",0L)
        if (busy || (!manual && (!automatic || now<checkAfter || now-last in 0L until 86_400_000L))) return
        checkAfter=now+3_600_000L
        checking=true
        status=null
        viewModelScope.launch {
            try {
                val result=withContext(Dispatchers.IO) { feed.check(installed) }
                preferences.edit().putLong("success",System.currentTimeMillis()).apply()
                available=result
                if (result==null) status="Новых версий для Android нет"
                else if (manual || preferences.getString("later",null)!=result.version.toString()) dialog=true
            } catch (e:CancellationException) { throw e }
            catch (_:Exception) {
                if (manual) status="Не удалось проверить обновления. Попробуй позже."
            } finally { checking=false }
        }
    }
    fun later() {
        dialog=false
        available?.let { preferences.edit().putString("later",it.version.toString()).apply() }
    }
    fun download() {
        val release=available ?: return
        if (busy) return
        percent=0
        status=null
        prepared=null
        viewModelScope.launch {
            try {
                withContext(Dispatchers.IO) {
                    directory.mkdirs()
                    require(directory.usableSpace > release.size + 10_000_000L)
                    staged.delete()
                    feed.fetch(release,staged) { p ->
                        ensureActive()
                        viewModelScope.launch { percent=p }
                    }
                    verifyArchive(appContext,staged,release.version)
                    kotlin.check(staged.renameTo(target))
                }
                prepared=release
                status="Файл и подпись проверены"
            } catch (e:CancellationException) { throw e }
            catch (_:IllegalArgumentException) {
                status="Версия, подпись или контрольная сумма не совпала. Установка отменена."
            } catch (_:Exception) {
                status="Не удалось загрузить и проверить APK. Проверь сеть и свободное место."
            } finally { staged.delete(); percent=-1 }
        }
    }
    fun install(start:(Intent)->Unit) {
        val release=prepared ?: return
        if (busy || !ready || needsPermission) return
        checking=true
        viewModelScope.launch {
            try {
                withContext(Dispatchers.IO) {
                    require(target.length()==release.size)
                    val sha = MessageDigest.getInstance("SHA-256")
                    target.inputStream().buffered().use { input ->
                        val block=ByteArray(65536)
                        while(true) {
                            val n=input.read(block)
                            if(n<0)break
                            sha.update(block,0,n)
                        }
                    }
                    require(sha.digest().hex()==release.sha256)
                    verifyArchive(appContext,target,release.version)
                }
                val uri=FileProvider.getUriForFile(appContext,appContext.packageName+".updates",target)
                start(Intent(Intent.ACTION_VIEW).setDataAndType(uri,"application/vnd.android.package-archive")
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
            } catch (e:CancellationException) { throw e }
            catch (_:Exception) {
                prepared=null
                status="Установка не началась. Проверь разрешение на установку приложений."
            } finally { checking=false }
        }
    }
    override fun onCleared() { feed.cancel() }
}
