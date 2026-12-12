/* 地图可见性回归：MapView 在登录层后面以 display:none 挂载，进入工作台后
 * 必须让 Leaflet 重新量尺寸，并按当前账号重取围栏。
 *
 * Leaflet 的真实布局依赖浏览器尺寸，jsdom 里没有；这里用可记录调用的替身，
 * 断言的是 MapView 自己有没有发出 invalidateSize / /api/fences。 */
import { flushPromises, mount } from '@vue/test-utils';
import { nextTick } from 'vue';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({ get: vi.fn(), warning: vi.fn() }));

vi.mock('../../../src/web/frontend/composables/useConsole', () => ({
  api: { get: mocks.get, post: vi.fn(), del: vi.fn() },
  probeConsole: () => Promise.resolve({}),
  rememberConsoleToken: () => {},
  currentConsoleToken: () => '',
}));

vi.mock('naive-ui', () => ({
  useDialog: () => ({ warning: mocks.warning }),
}));

const leaflet = vi.hoisted(() => {
  const layers: Array<{
    addTo: ReturnType<typeof vi.fn>;
    addLayer: ReturnType<typeof vi.fn>;
    clearLayers: ReturnType<typeof vi.fn>;
    getBounds: () => { isValid: () => boolean };
  }> = [];
  const layer = () => {
    const obj = {
      addTo: vi.fn(function (this: unknown) {
        return this;
      }),
      addLayer: vi.fn(),
      clearLayers: vi.fn(),
      bindPopup: vi.fn(function (this: unknown) {
        return this;
      }),
      getBounds: () => ({ isValid: () => false }),
    };
    layers.push(obj);
    return obj;
  };

  const map = {
    width: 0,
    height: 0,
    setView: vi.fn(function (this: unknown) {
      return this;
    }),
    dragging: { enable: vi.fn(), disable: vi.fn() },
    addLayer: vi.fn(),
    removeLayer: vi.fn(),
    getContainer: () => document.getElementById('map') || document.createElement('div'),
    invalidateSize: vi.fn(function (this: typeof map) {
      this.width = 600;
      this.height = 400;
      return this;
    }),
    getSize: vi.fn(function (this: typeof map) {
      return { x: this.width, y: this.height };
    }),
    fitBounds: vi.fn(),
    getZoom: () => 4,
    getCenter: () => ({ lat: 0, lng: 0 }),
    on: vi.fn(),
    off: vi.fn(),
    remove: vi.fn(),
    latLngToContainerPoint: () => ({ x: 0, y: 0 }),
    containerPointToLatLng: () => ({ lat: 0, lng: 0 }),
    setZoom: vi.fn(),
    panTo: vi.fn(),
  };
  return {
    map,
    layers,
    mapFactory: vi.fn(() => map),
    layerFactory: vi.fn(layer),
    featureGroup: vi.fn(layer),
  };
});

vi.mock('leaflet', () => ({
  default: {
    Icon: { Default: { mergeOptions: vi.fn() } },
    map: leaflet.mapFactory,
    tileLayer: leaflet.layerFactory,
    layerGroup: leaflet.layerFactory,
    featureGroup: leaflet.featureGroup,
    control: { layers: () => ({ addTo: vi.fn() }) },
    polygon: leaflet.layerFactory,
    polyline: leaflet.layerFactory,
    circleMarker: leaflet.layerFactory,
    marker: leaflet.layerFactory,
    rectangle: leaflet.layerFactory,
    divIcon: vi.fn(() => ({})),
    latLngBounds: vi.fn(() => ({})),
    point: vi.fn((x: number, y: number) => ({ x, y })),
  },
}));

import MapView from '../../../src/web/frontend/components/MapView.vue';
import { useConsoleSession } from '../../../src/web/frontend/composables/useConsoleSession';
import { useViewMode } from '../../../src/web/frontend/composables/useViewMode';

describe('MapView', () => {
  beforeEach(() => {
    document.body.innerHTML = '';
    mocks.get.mockReset();
    mocks.warning.mockReset();
    mocks.get.mockImplementation((url: string) => {
      if (url === '/api/fences') return Promise.resolve({ fences: [] });
      if (url === '/api/blockers') return Promise.resolve({ polys: [] });
      throw new Error(`未配置路由：${url}`);
    });
    leaflet.map.invalidateSize.mockClear();
    leaflet.map.width = 0;
    leaflet.map.height = 0;
    for (const key of ['__blockBound', '__drawBound', '__locBound']) {
      delete (leaflet.map as unknown as Record<string, unknown>)[key];
    }
    const session = useConsoleSession();
    session.entered.value = false;
    session.sessionId.value = '';
  });

  it('进入工作台后重新量尺寸并重取围栏', async () => {
    const host = document.createElement('div');
    document.body.appendChild(host);
    const wrapper = mount(MapView, { attachTo: host });
    await flushPromises();
    expect(leaflet.map.getSize()).toEqual({ x: 0, y: 0 });
    mocks.get.mockClear();

    const session = useConsoleSession();
    session.entered.value = true;
    await nextTick();
    await flushPromises();

    expect(leaflet.map.invalidateSize).toHaveBeenCalled();
    expect(leaflet.map.getSize()).toEqual({ x: 600, y: 400 });
    expect(mocks.get).toHaveBeenCalledWith('/api/fences');

    wrapper.unmount();
    host.remove();
  });

  it('禁区读取失败时禁用保存，重试成功后恢复', async () => {
    document.body.insertAdjacentHTML(
      'beforeend',
      '<button id="blockSave"></button><button id="blockStart"></button>' +
        '<button id="blockUndo"></button><button id="blockRetry"></button>' +
        '<span id="blockInfo"></span>',
    );
    mocks.get.mockImplementation((url: string) => {
      if (url === '/api/fences') return Promise.resolve({ fences: [] });
      if (url === '/api/blockers') return Promise.reject(new Error('需要控制台口令'));
      throw new Error(`未配置路由：${url}`);
    });

    const host = document.createElement('div');
    document.body.appendChild(host);
    const wrapper = mount(MapView, { attachTo: host });
    useConsoleSession().entered.value = true;
    await nextTick();
    await flushPromises();

    const save = document.getElementById('blockSave') as HTMLButtonElement;
    expect(save.disabled).toBe(true);
    expect((document.getElementById('blockRetry') as HTMLElement).style.display).toBe('');

    mocks.get.mockImplementation((url: string) => {
      if (url === '/api/fences') return Promise.resolve({ fences: [] });
      if (url === '/api/blockers') return Promise.resolve({ polys: [] });
      throw new Error(`未配置路由：${url}`);
    });
    (document.getElementById('blockRetry') as HTMLButtonElement).click();
    await flushPromises();

    expect(save.disabled).toBe(false);
    wrapper.unmount();
    host.remove();
  });

  it('切号后迟到的围栏响应不写入新账号', async () => {
    document.body.insertAdjacentHTML(
      'beforeend',
      '<select id="fenceSel"></select><span id="llInfo"></span>' +
        '<input id="llLat" /><input id="llLng" />',
    );
    let resolveFences: ((value: unknown) => void) | undefined;
    mocks.get.mockImplementation((url: string) => {
      if (url === '/api/fences') {
        return new Promise((resolve) => {
          resolveFences = resolve;
        });
      }
      if (url === '/api/blockers') return Promise.resolve({ polys: [] });
      throw new Error(`未配置路由：${url}`);
    });

    const host = document.createElement('div');
    document.body.appendChild(host);
    const wrapper = mount(MapView, { attachTo: host });
    useConsoleSession().entered.value = true;
    await nextTick();
    await flushPromises();

    (document.getElementById('llLat') as HTMLInputElement).value = '30.5';
    document.dispatchEvent(new CustomEvent('pace:session-reset'));
    expect((document.getElementById('llLat') as HTMLInputElement).value).toBe('');

    resolveFences?.({
      fences: [{ name: '新校区', ring: [[30, 104], [30.1, 104], [30.1, 104.1]] }],
    });
    await flushPromises();

    const sel = document.getElementById('fenceSel') as HTMLSelectElement;
    expect(sel.options).toHaveLength(1);
    expect(window.__fences).toEqual([]);

    wrapper.unmount();
    host.remove();
  });

  it('围栏重取时下拉框不按旧索引恢复选中', async () => {
    document.body.insertAdjacentHTML('beforeend', '<select id="fenceSel"></select>');
    const fences = [
      { name: '东操场', ring: [[30, 104], [30.1, 104], [30.1, 104.1]] },
      { name: '西操场', ring: [[30.2, 104], [30.3, 104], [30.3, 104.1]] },
    ];
    let resolveFences: ((value: unknown) => void) | undefined;
    mocks.get.mockImplementation((url: string) => {
      if (url === '/api/fences') {
        return new Promise((resolve) => {
          resolveFences = resolve;
        });
      }
      if (url === '/api/blockers') return Promise.resolve({ polys: [] });
      throw new Error(`未配置路由：${url}`);
    });

    const host = document.createElement('div');
    document.body.appendChild(host);
    const wrapper = mount(MapView, { attachTo: host });
    const session = useConsoleSession();
    session.entered.value = true;
    await nextTick();
    await flushPromises();

    resolveFences?.({ fences });
    await flushPromises();
    const sel = document.getElementById('fenceSel') as HTMLSelectElement;
    expect(sel.value).toBe('');
    sel.value = '1';

    // 换账号（会话 id 变化）会重取围栏；列表顺序变了也不能沿用旧索引。
    session.sessionId.value = 'B';
    await nextTick();
    await flushPromises();
    resolveFences?.({ fences: [fences[1], fences[0]] });
    await flushPromises();
    expect(sel.value).toBe('');

    wrapper.unmount();
    host.remove();
  });

  it('记录轨迹点位不足时也先清屏', async () => {
    const host = document.createElement('div');
    document.body.appendChild(host);
    const wrapper = mount(MapView, { attachTo: host });
    useConsoleSession().entered.value = true;
    await nextTick();
    await flushPromises();

    leaflet.layers.forEach((l) => l.clearLayers.mockClear());
    window.drawRecordTrack?.([[30, 104], [30.1, 104.1]]);
    window.drawRecordTrack?.([]);
    const cleared = leaflet.layers.reduce((n, l) => n + l.clearLayers.mock.calls.length, 0);
    expect(cleared).toBe(2);

    wrapper.unmount();
    host.remove();
  });

  it('看记录时预演围栏与打卡点一起让位，切回预演再挂回来', async () => {
    const host = document.createElement('div');
    document.body.appendChild(host);
    const wrapper = mount(MapView, { attachTo: host });
    useConsoleSession().entered.value = true;
    await nextTick();
    await flushPromises();

    const view = useViewMode();
    view.resetView();
    leaflet.featureGroup.mockClear();
    window.paceDrawPreview?.(
      [
        [30, 104],
        [30.1, 104.1],
      ],
      null,
      [{ lat: 30.05, lng: 104.05, passed: true }],
    );
    const previewLayer = leaflet.featureGroup.mock.results[0]?.value as
      | { addTo: ReturnType<typeof vi.fn> }
      | undefined;
    expect(previewLayer).toBeTruthy();

    leaflet.map.removeLayer.mockClear();
    view.setView('record', { detail: 'rrid 1', badge: '有效' });
    expect(view.mode.value).toBe('record');
    await flushPromises();
    expect(leaflet.map.removeLayer).toHaveBeenCalledWith(previewLayer);

    previewLayer?.addTo.mockClear();
    view.setView('preview', { detail: '2 km / 12.0 分', badge: '未提交' });
    await nextTick();
    expect(previewLayer?.addTo).toHaveBeenCalledWith(leaflet.map);

    // 记录视角下再查一次点位：只更新缓存，不挂图层、不挪视野。
    view.setView('record', { detail: 'rrid 2', badge: '有效' });
    await flushPromises();
    leaflet.featureGroup.mockClear();
    leaflet.map.fitBounds.mockClear();
    window.paceDrawPreview?.(
      [
        [30, 104],
        [30.1, 104.1],
      ],
      null,
      [],
    );
    const cached = leaflet.featureGroup.mock.results[0]?.value as
      | { addTo: ReturnType<typeof vi.fn> }
      | undefined;
    expect(cached).toBeTruthy();
    expect(cached?.addTo).not.toHaveBeenCalled();
    expect(leaflet.map.fitBounds).not.toHaveBeenCalled();

    // 切回预演才把缓存内容挂上来。
    view.setView('preview', { detail: '2 km / 12.0 分', badge: '未提交' });
    await nextTick();
    expect(cached?.addTo).toHaveBeenCalledWith(leaflet.map);

    wrapper.unmount();
    host.remove();
  });

  it('手绘为空时弹模态并返回 null', async () => {
    const host = document.createElement('div');
    document.body.appendChild(host);
    const wrapper = mount(MapView, { attachTo: host });
    useConsoleSession().entered.value = true;
    await nextTick();
    await flushPromises();

    expect(window.useDrawing?.()).toBeNull();
    expect(mocks.warning).toHaveBeenCalledWith(
      expect.objectContaining({ title: '先画一条线' }),
    );

    wrapper.unmount();
    host.remove();
  });

  it('空点位预览不清掉已查到的打卡点', async () => {
    document.body.insertAdjacentHTML(
      'beforeend',
      '<button id="blockSave"></button><button id="blockStart"></button>' +
        '<button id="blockUndo"></button><button id="blockRetry"></button>' +
        '<span id="blockInfo"></span>',
    );
    const poly = [
      [29, 103],
      [31, 103],
      [31, 105],
      [29, 105],
    ];
    mocks.get.mockImplementation((url: string) => {
      if (url === '/api/fences') return Promise.resolve({ fences: [] });
      if (url === '/api/blockers') return Promise.resolve({ polys: [poly] });
      throw new Error(`未配置路由：${url}`);
    });
    mocks.warning.mockImplementation((opts: { onNegativeClick?: () => void }) => {
      opts.onNegativeClick?.();
    });

    const host = document.createElement('div');
    document.body.appendChild(host);
    const wrapper = mount(MapView, { attachTo: host });
    useConsoleSession().entered.value = true;
    await nextTick();
    await flushPromises();

    const point = { index: 1, gcjLat: 30, gcjLng: 104 };
    window.paceDrawPreview?.([], { name: '操场', ring: [] }, [point]);
    window.paceDrawPreview?.([], { name: '操场', ring: [] }, []);
    (document.getElementById('blockSave') as HTMLButtonElement).click();
    await flushPromises();

    expect(mocks.warning).toHaveBeenCalledWith(
      expect.objectContaining({ title: '禁区压住了打卡点' }),
    );

    wrapper.unmount();
    host.remove();
  });
});
