// Shared STT/LLM provider catalogs, encrypted key registry, and SSRF URL checks.

import type { LlmProviderPresetId, SttEngineId } from "../types/app";

export const ENCRYPTED_API_KEY_KEYS = [
  "groq_api_key",
  "elevenlabs_api_key",
  "deepgram_api_key",
  "openai_api_key",
  "custom_stt_api_key",
  "anthropic_api_key",
  "gemini_api_key",
  "openrouter_api_key",
  "deepseek_api_key",
  "mistral_api_key",
  "cerebras_api_key",
  "custom_llm_api_key",
  "groq_llm_api_key",
  "openai_llm_api_key",
] as const;

export type EncryptedApiKeyKey = (typeof ENCRYPTED_API_KEY_KEYS)[number];

const ENCRYPTED_API_KEY_SET = new Set<string>(ENCRYPTED_API_KEY_KEYS);

export function isEncryptedApiKeyKey(key: string): key is EncryptedApiKeyKey {
  return ENCRYPTED_API_KEY_SET.has(key);
}

export type SttProviderTier = "free_recommended" | "paid" | "custom" | "offline";

export interface SttModelOption {
  readonly id: string;
  readonly label: string;
}

export interface SttProviderInfo {
  readonly id: SttEngineId;
  readonly name: string;
  readonly tier: SttProviderTier;
  readonly apiKeySetting: EncryptedApiKeyKey | null;
  readonly keyPlaceholder?: string;
  readonly consoleUrl?: string;
  readonly defaultModel: string;
  readonly models: readonly SttModelOption[];
  readonly supportsCustomModel?: boolean;
  readonly requiresBaseUrl?: boolean;
  readonly isOffline?: boolean;
}

export const STT_PROVIDERS: readonly SttProviderInfo[] = [
  {
    id: "groq",
    name: "Groq",
    tier: "free_recommended",
    apiKeySetting: "groq_api_key",
    keyPlaceholder: "gsk_...",
    consoleUrl: "https://console.groq.com/keys",
    defaultModel: "whisper-large-v3-turbo",
    models: [
      { id: "whisper-large-v3-turbo", label: "whisper-large-v3-turbo" },
      { id: "whisper-large-v3", label: "whisper-large-v3" },
    ],
  },
  {
    id: "elevenlabs",
    name: "ElevenLabs",
    tier: "paid",
    apiKeySetting: "elevenlabs_api_key",
    keyPlaceholder: "xi-...",
    consoleUrl: "https://elevenlabs.io/app/settings/api-keys",
    defaultModel: "scribe_v2",
    models: [
      { id: "scribe_v2", label: "scribe_v2" },
      { id: "scribe_v1", label: "scribe_v1" },
    ],
  },
  {
    id: "deepgram",
    name: "Deepgram",
    tier: "paid",
    apiKeySetting: "deepgram_api_key",
    keyPlaceholder: "dg_...",
    consoleUrl: "https://console.deepgram.com/",
    defaultModel: "nova-3",
    models: [
      { id: "nova-3", label: "nova-3" },
      { id: "nova-2", label: "nova-2" },
    ],
  },
  {
    id: "openai",
    name: "OpenAI",
    tier: "paid",
    apiKeySetting: "openai_api_key",
    keyPlaceholder: "sk-...",
    consoleUrl: "https://platform.openai.com/api-keys",
    defaultModel: "gpt-4o-mini-transcribe",
    models: [
      { id: "gpt-4o-mini-transcribe", label: "gpt-4o-mini-transcribe" },
      { id: "gpt-4o-transcribe", label: "gpt-4o-transcribe" },
      { id: "whisper-1", label: "whisper-1 (timestamps)" },
    ],
    supportsCustomModel: true,
  },
  {
    id: "custom_openai",
    name: "Custom OpenAI",
    tier: "custom",
    apiKeySetting: "custom_stt_api_key",
    keyPlaceholder: "sk-...",
    defaultModel: "whisper-1",
    models: [],
    requiresBaseUrl: true,
    supportsCustomModel: true,
  },
  {
    id: "whisper_cpp",
    name: "whisper.cpp",
    tier: "offline",
    apiKeySetting: null,
    defaultModel: "",
    models: [],
    isOffline: true,
  },
] as const;

export function getSttProvider(id: string): SttProviderInfo | undefined {
  return STT_PROVIDERS.find((provider) => provider.id === id);
}

export interface LlmProviderPresetInfo {
  readonly id: LlmProviderPresetId;
  readonly name: string;
  readonly engine: "openai_compatible" | "anthropic";
  readonly baseUrl: string;
  readonly defaultModel: string;
  readonly models: readonly string[];
  readonly isLocal: boolean;
  readonly editableBaseUrl: boolean;
  readonly apiKeySetting: EncryptedApiKeyKey;
  readonly keyPlaceholder?: string;
  readonly consoleUrl?: string;
  readonly canReuseSttKey?: "groq" | "openai";
}

export const LLM_PROVIDER_PRESETS: readonly LlmProviderPresetInfo[] = [
  {
    id: "groq",
    name: "Groq",
    engine: "openai_compatible",
    baseUrl: "https://api.groq.com/openai/v1",
    defaultModel: "llama-3.1-8b-instant",
    models: ["llama-3.1-8b-instant", "llama-3.3-70b-versatile"],
    isLocal: false,
    editableBaseUrl: false,
    apiKeySetting: "groq_llm_api_key",
    keyPlaceholder: "gsk_...",
    consoleUrl: "https://console.groq.com/keys",
    canReuseSttKey: "groq",
  },
  {
    id: "openai",
    name: "OpenAI",
    engine: "openai_compatible",
    baseUrl: "https://api.openai.com/v1",
    defaultModel: "gpt-4o-mini",
    models: ["gpt-4o-mini", "gpt-4o"],
    isLocal: false,
    editableBaseUrl: false,
    apiKeySetting: "openai_llm_api_key",
    keyPlaceholder: "sk-...",
    consoleUrl: "https://platform.openai.com/api-keys",
    canReuseSttKey: "openai",
  },
  {
    id: "gemini",
    name: "Google Gemini",
    engine: "openai_compatible",
    baseUrl: "https://generativelanguage.googleapis.com/v1beta/openai",
    defaultModel: "gemini-2.5-flash",
    models: ["gemini-2.5-flash", "gemini-2.5-flash-lite"],
    isLocal: false,
    editableBaseUrl: false,
    apiKeySetting: "gemini_api_key",
    keyPlaceholder: "AIza...",
    consoleUrl: "https://aistudio.google.com/apikey",
  },
  {
    id: "openrouter",
    name: "OpenRouter",
    engine: "openai_compatible",
    baseUrl: "https://openrouter.ai/api/v1",
    defaultModel: "meta-llama/llama-3.1-8b-instruct",
    models: ["meta-llama/llama-3.1-8b-instruct", "openai/gpt-4o-mini"],
    isLocal: false,
    editableBaseUrl: false,
    apiKeySetting: "openrouter_api_key",
    keyPlaceholder: "sk-or-...",
    consoleUrl: "https://openrouter.ai/keys",
  },
  {
    id: "deepseek",
    name: "DeepSeek",
    engine: "openai_compatible",
    baseUrl: "https://api.deepseek.com/v1",
    defaultModel: "deepseek-chat",
    models: ["deepseek-chat"],
    isLocal: false,
    editableBaseUrl: false,
    apiKeySetting: "deepseek_api_key",
    keyPlaceholder: "sk-...",
    consoleUrl: "https://platform.deepseek.com/api_keys",
  },
  {
    id: "mistral",
    name: "Mistral",
    engine: "openai_compatible",
    baseUrl: "https://api.mistral.ai/v1",
    defaultModel: "mistral-small-latest",
    models: ["mistral-small-latest", "mistral-large-latest"],
    isLocal: false,
    editableBaseUrl: false,
    apiKeySetting: "mistral_api_key",
    keyPlaceholder: "mistral_...",
    consoleUrl: "https://console.mistral.ai/api-keys",
  },
  {
    id: "cerebras",
    name: "Cerebras",
    engine: "openai_compatible",
    baseUrl: "https://api.cerebras.ai/v1",
    defaultModel: "llama3.1-8b",
    models: ["llama3.1-8b", "llama-3.3-70b"],
    isLocal: false,
    editableBaseUrl: false,
    apiKeySetting: "cerebras_api_key",
    keyPlaceholder: "csk-...",
    consoleUrl: "https://cloud.cerebras.ai/",
  },
  {
    id: "custom_cloud",
    name: "Custom Cloud (OpenAI-Compatible)",
    engine: "openai_compatible",
    baseUrl: "",
    defaultModel: "",
    models: [],
    isLocal: false,
    editableBaseUrl: true,
    apiKeySetting: "custom_llm_api_key",
    keyPlaceholder: "sk-...",
  },
  {
    id: "local_ollama",
    name: "Ollama (Local)",
    engine: "openai_compatible",
    baseUrl: "http://localhost:11434/v1",
    defaultModel: "qwen2.5:3b",
    models: ["qwen2.5:3b", "llama3.2:3b"],
    isLocal: true,
    editableBaseUrl: true,
    apiKeySetting: "custom_llm_api_key",
  },
  {
    id: "local_lm_studio",
    name: "LM Studio (Local)",
    engine: "openai_compatible",
    baseUrl: "http://localhost:1234/v1",
    defaultModel: "",
    models: [],
    isLocal: true,
    editableBaseUrl: true,
    apiKeySetting: "custom_llm_api_key",
  },
  {
    id: "local_llama_server",
    name: "llama-server (Local)",
    engine: "openai_compatible",
    baseUrl: "http://localhost:8080/v1",
    defaultModel: "",
    models: [],
    isLocal: true,
    editableBaseUrl: true,
    apiKeySetting: "custom_llm_api_key",
  },
  {
    id: "custom_local",
    name: "Custom Local Server",
    engine: "openai_compatible",
    baseUrl: "http://localhost:11434/v1",
    defaultModel: "",
    models: [],
    isLocal: true,
    editableBaseUrl: true,
    apiKeySetting: "custom_llm_api_key",
  },
  {
    id: "anthropic",
    name: "Anthropic Claude",
    engine: "anthropic",
    baseUrl: "https://api.anthropic.com",
    defaultModel: "claude-haiku-4-5",
    models: ["claude-haiku-4-5", "claude-sonnet-4-5"],
    isLocal: false,
    editableBaseUrl: false,
    apiKeySetting: "anthropic_api_key",
    keyPlaceholder: "sk-ant-...",
    consoleUrl: "https://console.anthropic.com/settings/keys",
  },
] as const;

export function getLlmPreset(id: string): LlmProviderPresetInfo | undefined {
  return LLM_PROVIDER_PRESETS.find((preset) => preset.id === id);
}

export type ApiBaseUrlValidation =
  | "ok"
  | "empty"
  | "invalid_url"
  | "https_required"
  | "loopback_required"
  | "forbidden_host";

const CONTROL_CHAR_RE = /[\u0000-\u001F\u007F]/;

function parseIpv4(host: string): [number, number, number, number] | null {
  const parts = host.split(".");
  if (parts.length !== 4) return null;
  const nums: number[] = [];
  for (const part of parts) {
    if (!/^\d+$/.test(part)) return null;
    const value = Number(part);
    if (!Number.isInteger(value) || value < 0 || value > 255) return null;
    nums.push(value);
  }
  return [nums[0], nums[1], nums[2], nums[3]];
}

function isForbiddenIpv4(octets: [number, number, number, number]): boolean {
  const [a, b, c, d] = octets;
  const isUnspecified = a === 0 && b === 0 && c === 0 && d === 0;
  const isLinkLocal = a === 169 && b === 254;
  const isMulticast = a >= 224 && a <= 239;
  const isBroadcast = a === 255 && b === 255 && c === 255 && d === 255;
  return isUnspecified || isLinkLocal || isMulticast || isBroadcast;
}

function parseIpv6Hextets(rawHost: string): number[] | null {
  if (!rawHost.startsWith("[") || !rawHost.endsWith("]")) return null;
  const inner = rawHost.slice(1, -1).toLowerCase();
  const doubleColonParts = inner.split("::");
  if (doubleColonParts.length > 2) return null;

  const parseSide = (side: string): number[] | null => {
    if (!side) return [];
    const tokens = side.split(":");
    const out: number[] = [];
    for (let i = 0; i < tokens.length; i += 1) {
      const token = tokens[i];
      if (i === tokens.length - 1 && token.includes(".")) {
        const ipv4 = parseIpv4(token);
        if (!ipv4) return null;
        out.push((ipv4[0] << 8) | ipv4[1], (ipv4[2] << 8) | ipv4[3]);
      } else {
        if (!/^[0-9a-f]{1,4}$/.test(token)) return null;
        out.push(Number.parseInt(token, 16));
      }
    }
    return out;
  };

  const left = parseSide(doubleColonParts[0]);
  if (!left) return null;
  if (doubleColonParts.length === 1) {
    return left.length === 8 ? left : null;
  }
  const right = parseSide(doubleColonParts[1]);
  if (!right) return null;
  const missing = 8 - (left.length + right.length);
  if (missing < 1) return null;
  return [...left, ...Array<number>(missing).fill(0), ...right];
}

function isLoopbackHost(hostname: string): boolean {
  if (hostname === "localhost") return true;
  const ipv4 = parseIpv4(hostname);
  if (ipv4) return ipv4[0] === 127;
  const ipv6 = parseIpv6Hextets(hostname);
  if (ipv6) {
    return (
      ipv6[0] === 0 &&
      ipv6[1] === 0 &&
      ipv6[2] === 0 &&
      ipv6[3] === 0 &&
      ipv6[4] === 0 &&
      ipv6[5] === 0 &&
      ipv6[6] === 0 &&
      ipv6[7] === 1
    );
  }
  return false;
}

function isForbiddenHost(hostname: string): boolean {
  const ipv4 = parseIpv4(hostname);
  if (ipv4) return isForbiddenIpv4(ipv4);

  const ipv6 = parseIpv6Hextets(hostname);
  if (!ipv6) return false;

  const isUnspecified = ipv6.every((h) => h === 0);
  const isLinkLocal = (ipv6[0] & 0xffc0) === 0xfe80;
  const isMulticast = (ipv6[0] & 0xff00) === 0xff00;
  const isIpv4Mapped =
    ipv6[0] === 0 &&
    ipv6[1] === 0 &&
    ipv6[2] === 0 &&
    ipv6[3] === 0 &&
    ipv6[4] === 0 &&
    ipv6[5] === 0xffff;
  const mappedForbidden =
    isIpv4Mapped &&
    isForbiddenIpv4([
      ipv6[6] >> 8,
      ipv6[6] & 0xff,
      ipv6[7] >> 8,
      ipv6[7] & 0xff,
    ]);

  return isUnspecified || isLinkLocal || isMulticast || mappedForbidden;
}

export function validateApiBaseUrl(
  raw: string,
  requireLoopback = false,
): ApiBaseUrlValidation {
  const trimmed = raw.trim();
  if (!trimmed) return "empty";
  if (CONTROL_CHAR_RE.test(trimmed) || trimmed.includes("\\")) {
    return "invalid_url";
  }

  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return "invalid_url";
  }

  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    return "invalid_url";
  }
  if (parsed.username || parsed.password || parsed.search || parsed.hash) {
    return "invalid_url";
  }

  const hostname = parsed.hostname.toLowerCase();
  if (!hostname) return "invalid_url";
  if (isForbiddenHost(hostname)) return "forbidden_host";

  const loopback = isLoopbackHost(hostname);
  if (requireLoopback && !loopback) return "loopback_required";
  if (parsed.protocol === "http:" && !loopback) return "https_required";
  return "ok";
}
