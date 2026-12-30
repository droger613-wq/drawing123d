// 沒有積木在跑時，開場鏡頭跟著的物件。
import { Box3, Vector3 } from 'three';
import { eyeOf } from './camera.js';

/// 開場鏡頭錄的時候為主的物件；沒有程式在跑時，播放要知道它在哪裡。
export function mainObject(gltf, start, view) {
  const node = start?.about?.node;
  let main = null;
  if (node != null) gltf.scene.traverse((o) => (main ??= gltf.parser.associations.get(o)?.nodes === node ? o : null));
  let hidden = false;
  let pushed = null;
  const box = () => main && new Box3().setFromObject(main);
  return {
    /// 錄製推著走的那一段（公尺）；畫完就退回，動畫段落才能照常設定它的位置。
    push: () => {
      const by = main && view.shifts.get(start.about.object);
      if (!by) return;
      pushed = main.position.clone();
      const to = main.parent.localToWorld(main.position.clone()).add(new Vector3(...by));
      main.position.copy(main.parent.worldToLocal(to));
    },
    release: () => {
      if (pushed) main.position.copy(pushed);
      pushed = null;
    },
    center: () => box()?.getCenter(new Vector3()).toArray(),
    box: () => (main ? eyeOf(box()) : null),
    show: (on) => {
      // 沒變就不動，物件要不要畫還有程式在管
      if (main && hidden === on) main.visible = on;
      hidden = !on;
    },
  };
}
