/* 地图可见性回归：MapView 在登录层后面以 display:none 挂载，进入工作台后
 * 必须让 Leaflet 重新量尺寸，并按当前账号重取围栏。
 *
 * Leaflet 的真实布局依赖浏览器尺寸，jsdom 里没有；这里用可记录调用的替身，
 * 断言的是 MapView 自己有没有发出 invalidateSize / /api/fences。 */
import { flushPromises, mount } from '@vue/test-utils';
import { nextTick } from 'vue';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({ get: vi.fn() }));

vi.mock('../../../src/web/frontend/composables/useConsole', () => ({
  api: { get: mocks.get, post: vi.fn(), del: vi.fn() },
  probeConsole: () => Promise.resolve({}),
  rememberConsoleToken: () => {},
  currentConsoleToken: () => '',
}));

vi.mock('naive-ui', () => ({
  useDialog: () => ({ warning: vi.fn() }),
}));

const leaflet = vi.hoisted(() => {
  const layer = () => ({
    addTo: vi.fn(function (this: unknown) {
      return this;
    }),
    addLayer: vi.fn(),
    clearLayers: vi.fn(),
    getBounds: () => ({ isValid: () => false }),
  });
  const map = {
    width: 0,
    height: 0,
    setView: vi.fn(function (this: unknown) {
      return this;
    }),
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

describe('MapView', () => {
  beforeEach(() => {
    mocks.get.mockReset();
    mocks.get.mockImplementation((url: string) => {
      if (url === '/api/fences') return Promise.resolve({ fences: [] });
      if (url === '/api/blockers') return Promise.resolve({ polys: [] });
      throw new Error(`未配置路由：${url}`);
    });
    leaflet.map.invalidateSize.mockClear();
    leaflet.map.width = 0;
    leaflet.map.height = 0;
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
});
