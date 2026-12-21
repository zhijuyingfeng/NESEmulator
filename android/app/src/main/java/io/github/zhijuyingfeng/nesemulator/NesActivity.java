package io.github.zhijuyingfeng.nesemulator;

import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.util.Log;

import org.libsdl.app.SDLActivity;

import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;

/**
 * NES Emulator activity: SDL3 is linked statically into libnes_app.so, so only
 * that library is loaded. Adds SAF helpers used from Rust (via JNI) to import
 * ROMs chosen in the system file picker or opened from a file manager.
 */
public class NesActivity extends SDLActivity {
    private static final String TAG = "NESEmulator";
    private static volatile String pendingUri = null;

    @Override
    protected String[] getLibraries() {
        return new String[] { "nes_app" };
    }

    /**
     * SDL3 is linked into libnes_app.so, but Rust's cdylib version script does
     * not export SDL's JNI_OnLoad, so System.loadLibrary cannot call it. Invoke
     * SDL's JNI_OnLoad explicitly so SDLActivity's native methods exist before
     * SDLActivity.onCreate calls nativeGetVersion/nativeSetupJNI.
     */
    @Override
    public void loadLibraries() {
        super.loadLibraries();
        nativeInitSDLJNI();
    }

    private static native void nativeInitSDLJNI();

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        // Capture the launch URI before SDLActivity.onCreate sees it. SDL's
        // Java layer would otherwise report the content:// path as a dropped
        // file (its getPath() is not a readable filesystem path).
        Intent intent = getIntent();
        captureIntent(intent);
        if (intent != null && intent.getData() != null) {
            Intent clean = new Intent(intent);
            clean.setData(null);
            setIntent(clean);
        }
        super.onCreate(savedInstanceState);
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        captureIntent(intent);
    }

    private static void captureIntent(Intent intent) {
        if (intent == null) {
            return;
        }
        String action = intent.getAction();
        Uri data = intent.getData();
        if ((Intent.ACTION_VIEW.equals(action) || Intent.ACTION_SEND.equals(action)) && data != null) {
            pendingUri = data.toString();
        }
    }

    /** Called from Rust (JNI): returns and clears a pending content:// ROM URI. */
    public static synchronized String takePendingUri() {
        String uri = pendingUri;
        pendingUri = null;
        return uri;
    }

    /**
     * Called from Rust (JNI): copies a content:// (or file://) URI into the
     * app's persistent files directory and returns the local path, or null on
     * failure. Files live outside the cache so the recent-ROM entry survives
     * cache eviction and app restarts.
     */
    public static String copyContentToAppStorage(String uriString) {
        try {
            Uri uri = Uri.parse(uriString);
            String name = uri.getLastPathSegment();
            if (name == null || name.isEmpty()) {
                name = "rom.nes";
            }
            name = name.replaceAll("[^A-Za-z0-9._-]", "_");
            File dir = new File(SDLActivity.getContext().getFilesDir(), "roms");
            if (!dir.exists() && !dir.mkdirs()) {
                return null;
            }
            File out = new File(dir, name);
            try (InputStream in = SDLActivity.getContext().getContentResolver().openInputStream(uri);
                 FileOutputStream os = new FileOutputStream(out)) {
                if (in == null) {
                    return null;
                }
                byte[] buffer = new byte[64 * 1024];
                int read;
                while ((read = in.read(buffer)) > 0) {
                    os.write(buffer, 0, read);
                }
            }
            return out.getAbsolutePath();
        } catch (Exception error) {
            Log.e(TAG, "copyContentToAppStorage failed", error);
            return null;
        }
    }
}
