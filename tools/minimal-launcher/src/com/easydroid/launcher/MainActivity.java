package com.easydroid.launcher;

import android.app.Activity;
import android.content.ComponentName;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.graphics.Color;
import android.os.Bundle;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

import java.text.SimpleDateFormat;
import java.util.Collections;
import java.util.Comparator;
import java.util.Date;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Set;

/** Minimal, compatible HOME activity for EasyDroid.
 *  Uses only framework APIs so it can be built offline against android.jar
 *  without Launcher3/QuickStep. Deliberately avoids anonymous classes/lambdas
 *  so the dex step also works with the locally installed build-tools. */
public class MainActivity extends Activity implements Comparator<ResolveInfo>, View.OnClickListener {
    private LinearLayout mAppList;
    private TextView mClock;
    private PackageManager mPm;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        mPm = getPackageManager();

        // GuestComposer's Device-composition path produces a black frame for
        // this VM's full-screen launcher, while the all-Client path (used when
        // any layer is a dim/SolidColor layer, e.g. behind a dialog) works.
        // FLAG_DIM_BEHIND makes WindowManager add such a layer; 0.01 keeps the
        // dim imperceptible while forcing RenderEngine client composition.
        WindowManager.LayoutParams wlp = getWindow().getAttributes();
        wlp.flags |= WindowManager.LayoutParams.FLAG_DIM_BEHIND;
        wlp.dimAmount = 0.01f;
        getWindow().setAttributes(wlp);

        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        // Deliberately translucent: the gfxstream/GuestComposer HWC in this VM
        // cannot compose opaque full-screen Device layers correctly (they come
        // out black and cover SystemUI). A translucent launcher is forced onto
        // the Client (RenderEngine/client-target) path, which works.
        root.setBackgroundColor(Color.argb(230, 18, 22, 30));
        root.setPadding(48, 40, 48, 32);

        TextView title = new TextView(this);
        title.setText("EasyDroid Desktop");
        title.setTextColor(Color.WHITE);
        title.setTextSize(30);
        root.addView(title);

        mClock = new TextView(this);
        mClock.setTextColor(Color.rgb(150, 180, 200));
        mClock.setTextSize(16);
        root.addView(mClock);
        updateClock();

        TextView hint = new TextView(this);
        hint.setText("Tap an app to launch");
        hint.setTextColor(Color.rgb(120, 140, 160));
        hint.setTextSize(14);
        hint.setPadding(0, 8, 0, 16);
        root.addView(hint);

        ScrollView scroll = new ScrollView(this);
        mAppList = new LinearLayout(this);
        mAppList.setOrientation(LinearLayout.VERTICAL);
        scroll.addView(mAppList);
        root.addView(scroll, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        setContentView(root);
        populateApps();
    }

    @Override
    protected void onResume() {
        super.onResume();
        updateClock();
        populateApps();
    }

    @Override
    public int compare(ResolveInfo a, ResolveInfo b) {
        String la = a.loadLabel(mPm).toString().toLowerCase(Locale.ROOT);
        String lb = b.loadLabel(mPm).toString().toLowerCase(Locale.ROOT);
        return la.compareTo(lb);
    }

    @Override
    public void onClick(View v) {
        Object tag = v.getTag();
        if (!(tag instanceof ComponentName)) return;
        ComponentName cn = (ComponentName) tag;
        Intent launch = new Intent(Intent.ACTION_MAIN);
        launch.addCategory(Intent.CATEGORY_LAUNCHER);
        launch.setComponent(cn);
        launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        try {
            startActivity(launch);
        } catch (Exception e) {
            Toast.makeText(this, "Cannot open " + cn.getPackageName(), Toast.LENGTH_SHORT).show();
        }
    }

    private void updateClock() {
        mClock.setText(new SimpleDateFormat("EEEE  HH:mm", Locale.getDefault()).format(new Date()));
    }

    private void populateApps() {
        mAppList.removeAllViews();
        Intent main = new Intent(Intent.ACTION_MAIN);
        main.addCategory(Intent.CATEGORY_LAUNCHER);
        List<ResolveInfo> apps = mPm.queryIntentActivities(main, 0);
        Collections.sort(apps, this);

        Set<String> seen = new HashSet<String>();
        for (int i = 0; i < apps.size(); i++) {
            ResolveInfo ri = apps.get(i);
            final String pkg = ri.activityInfo.packageName;
            final String cls = ri.activityInfo.name;
            if (pkg.equals(getPackageName())) continue;
            if (!seen.add(pkg + "/" + cls)) continue;
            final String label = ri.loadLabel(mPm).toString();

            Button button = new Button(this);
            button.setText(label);
            button.setAllCaps(false);
            button.setTextSize(18);
            button.setGravity(Gravity.CENTER_VERTICAL | Gravity.START);
            button.setPadding(24, 0, 24, 0);
            button.setTag(new ComponentName(pkg, cls));
            button.setOnClickListener(this);
            mAppList.addView(button, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, 150));
        }
    }
}
