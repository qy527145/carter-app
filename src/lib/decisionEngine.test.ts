import { describe, expect, test } from "bun:test";
import type { AppSettings, AssistantSettings, ModelRow } from "./api";
import {
  DECISION_MODEL_DEFAULT,
  decisionEndpoint,
  engineState,
  jevConfigured,
  llmChoiceLabel,
} from "./decisionEngine";

const app = (patch: Partial<AppSettings> = {}): AppSettings =>
  ({
    decision_base_url: "",
    decision_model: DECISION_MODEL_DEFAULT,
    ...patch,
  }) as AppSettings;

const assistant = (patch: Partial<AssistantSettings> = {}): AssistantSettings =>
  ({ eval_model: null, ...patch }) as AssistantSettings;

const models = [
  { reference: "ds/haiku", label: "Haiku", api_name: "haiku" },
] as ModelRow[];

describe("decisionEndpoint", () => {
  test("a bare host gets /v1/decisions", () => {
    expect(decisionEndpoint("http://192.168.1.10/ai_key")).toBe(
      "http://192.168.1.10/ai_key/v1/decisions",
    );
  });

  test("a base ending in /v1 only gets the tail", () => {
    expect(decisionEndpoint("https://api.example.com/v1/")).toBe(
      "https://api.example.com/v1/decisions",
    );
  });

  test("a full endpoint is used as is", () => {
    expect(decisionEndpoint("http://127.0.0.1:8000/v1/decisions")).toBe(
      "http://127.0.0.1:8000/v1/decisions",
    );
  });

  test("empty stays empty instead of inventing an address", () => {
    expect(decisionEndpoint("  ")).toBe("");
  });
});

test("jevConfigured only cares about the address", () => {
  expect(jevConfigured(app())).toBe(false);
  expect(jevConfigured(app({ decision_base_url: " http://x " }))).toBe(true);
});

test("llmChoiceLabel resolves pointers and concrete models", () => {
  expect(llmChoiceLabel(assistant(), models)).toBe("默认（副模型）");
  expect(llmChoiceLabel(assistant({ eval_model: "@main" }), models)).toBe("主模型");
  expect(llmChoiceLabel(assistant({ eval_model: "@fast" }), models)).toBe("副模型");
  expect(llmChoiceLabel(assistant({ eval_model: "ds/haiku" }), models)).toBe("ds/Haiku");
});

test("engineState names the active model and flags a missing address", () => {
  expect(engineState("llm", assistant({ eval_model: "@fast" }), app(), models)).toEqual({
    blocked: false,
    text: "副模型",
  });
  expect(engineState("jev", assistant(), app(), models)).toEqual({
    blocked: true,
    text: "还没填接口地址",
  });
  expect(
    engineState(
      "jev",
      assistant(),
      app({ decision_base_url: "http://x", decision_model: "" }),
      models,
    ),
  ).toEqual({ blocked: false, text: DECISION_MODEL_DEFAULT });
});
