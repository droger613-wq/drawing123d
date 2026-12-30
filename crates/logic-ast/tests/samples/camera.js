d123.variables({"var1": "分數"});
d123.on("start", { block: "e1", again: "ignore" }, function* (run) {
  run.step("s1");
  run.cameraPlayer("turn", false);
  run.step("s2");
  yield* run.cameraTo("cam_door", 2);
  run.step("s6");
  yield* run.cameraPlay("cam_door");
  run.step("s3");
  yield* run.cameraLook("s_lamp", 1);
  run.step("s4");
  yield* run.cameraZoom(2, 0.5);
  run.step("s5");
  run.cameraPlayer("turn", true);
});
