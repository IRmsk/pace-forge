package dev.irmsk.paceforge;

import android.app.Activity;
import android.content.Intent;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.view.View;
import android.view.ViewGroup;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.LinearLayout;
import android.widget.TextView;

import java.io.File;
import java.io.IOException;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.net.Socket;

/** 唯一的活动：起本地服务，等端口通了把控制台塞进 WebView。 */
public final class MainActivity extends Activity {
    private WebView web;
    private TextView status;
    private int port;
    private final Handler ui = new Handler(Looper.getMainLooper());

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        // 控制台是长时间盯着的页面，别让屏幕自己灭。
        getWindow().addFlags(android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        port = pickFreePort();
        buildUi();
        startForegroundService(new Intent(this, ServerService.class)
                .putExtra(ServerService.EXTRA_PORT, port));
        waitForServer();
    }

    private void buildUi() {
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        status = new TextView(this);
        status.setText("正在启动本地服务 127.0.0.1:" + port + " …");
        status.setPadding(48, 48, 48, 48);
        web = new WebView(this);
        web.setVisibility(View.GONE);
        WebSettings settings = web.getSettings();
        settings.setJavaScriptEnabled(true);
        settings.setDomStorageEnabled(true);
        settings.setDatabaseEnabled(true);
        settings.setAllowFileAccess(false);
        web.setWebViewClient(new WebViewClient());
        root.addView(status, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        root.addView(web, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        setContentView(root);
    }

    private void waitForServer() {
        new Thread(() -> {
            boolean up = false;
            for (int i = 0; i < 240 && !up; i++) {
                try (Socket probe = new Socket()) {
                    probe.connect(new InetSocketAddress("127.0.0.1", port), 300);
                    up = true;
                } catch (IOException notYet) {
                    try {
                        Thread.sleep(500);
                    } catch (InterruptedException stop) {
                        return;
                    }
                }
            }
            boolean ready = up;
            ui.post(() -> {
                if (ready) {
                    status.setVisibility(View.GONE);
                    web.setVisibility(View.VISIBLE);
                    web.loadUrl("http://127.0.0.1:" + port + "/");
                } else {
                    status.setText("本地服务没起来。日志："
                            + new File(getFilesDir(), "server.log").getAbsolutePath()
                            + "\n\n" + readTail(new File(getFilesDir(), "server.log"), 4000));
                }
            });
        }, "server-probe").start();
    }

    /** 失败时把日志尾巴直接摊在屏幕上，省得为了看一行错误去连 adb。 */
    private static String readTail(File file, int limit) {
        try (java.io.RandomAccessFile raf = new java.io.RandomAccessFile(file, "r")) {
            long length = raf.length();
            int size = (int) Math.min(length, limit);
            byte[] tail = new byte[size];
            raf.seek(length - size);
            raf.readFully(tail);
            return new String(tail, java.nio.charset.StandardCharsets.UTF_8);
        } catch (IOException e) {
            return "(读不到日志: " + e + ")";
        }
    }

    /** 让内核挑一个空闲端口，避免和别的应用抢 9999。 */
    private int pickFreePort() {
        try (ServerSocket socket = new ServerSocket(0)) {
            return socket.getLocalPort();
        } catch (IOException e) {
            return 9999;
        }
    }

    @Override
    public void onBackPressed() {
        if (web != null && web.canGoBack()) {
            web.goBack();
        } else {
            moveTaskToBack(true);
        }
    }
}
