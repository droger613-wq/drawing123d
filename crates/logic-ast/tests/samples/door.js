d123.variables({"var1": "分數"});
d123.on("click", { block: "a1", again: "ignore", object: "s_door" }, function* (run) {
  run.step("a2");
  yield* run.nodeTo("m_1", "rz", 90, 1.5);
  run.step("a3");
  yield* run.wait(1);
  run.step("a4");
  if (run.nodeValue("m_1", "rz") > 80) {
    run.step("a5");
    yield* run.pathTo("m_2", 100, 2);
    run.step("a6");
    run.addVar("var1", 1);
  } else {
    run.step("a7");
    run.setColor("s_lamp", "#808890");
  }
});
d123.on("limit", { block: "b1", again: "ignore", node: "m_1", axis: "rz", end: "max" }, function* (run) {
  run.step("b2");
  run.setColor("s_lamp", "#f5c518");
});
