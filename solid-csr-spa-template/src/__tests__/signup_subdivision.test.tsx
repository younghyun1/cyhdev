import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { flush } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { api } = vi.hoisted(() => ({
  api: {
    countryList: vi.fn(),
    languageList: vi.fn(),
    countrySubdivisions: vi.fn(),
    signup: vi.fn(),
  },
}));

vi.mock("@solidjs/router", () => ({ useNavigate: () => vi.fn() }));

vi.mock("../services/all_api", () => ({
  authApi: { signup: api.signup },
  dropdownApi: {
    countryList: api.countryList,
    languageList: api.languageList,
    countrySubdivisions: api.countrySubdivisions,
  },
  i18nApi: { getUiTextBundle: vi.fn() },
}));

import { EN_US_DEFAULT_TEXTS } from "../i18n/defaults/en-us";
import SignupPage from "../pages/signup";

const KOREA = 410;
const UNITED_STATES = 840;
const SEOUL = 11;
const COLORADO = 99;

const answer = <T,>(data: T) => ({ success: true, data, meta: {} });
const country = (code: number, name: string) => ({
  country_code: code,
  country_eng_name: name,
  country_flag: "",
  country_primary_language: 1,
});
const subdivision = (id: number, countryCode: number, name: string) => ({
  country_code: countryCode,
  subdivision_code: name.slice(0, 2).toUpperCase(),
  subdivision_id: id,
  subdivision_name: name,
});

const SUBDIVISIONS: Readonly<Record<number, unknown>> = {
  [KOREA]: [subdivision(SEOUL, KOREA, "Seoul")],
  [UNITED_STATES]: [subdivision(COLORADO, UNITED_STATES, "Colorado")],
};

const selects = (container: HTMLElement) => {
  const [countrySelect, languageSelect, subdivisionSelect] = Array.from(
    container.querySelectorAll("select"),
  );
  if (!countrySelect || !languageSelect || !subdivisionSelect) {
    throw new Error("the signup form is missing a select");
  }
  return { countrySelect, languageSelect, subdivisionSelect };
};

const optionValues = (select: HTMLSelectElement): string[] =>
  Array.from(select.options, (option) => option.value);

const choose = (select: HTMLSelectElement, value: number): void => {
  fireEvent.input(select, { target: { value: String(value) } });
};

/** Fills the text fields and the language, then submits with every write applied. */
const submit = (container: HTMLElement, languageSelect: HTMLSelectElement): void => {
  const fill = (placeholder: string, value: string) =>
    fireEvent.input(screen.getByPlaceholderText(placeholder), { target: { value } });
  fill(EN_US_DEFAULT_TEXTS["common.username"], "newmember");
  fill(EN_US_DEFAULT_TEXTS["common.email"], "new@example.test");
  fill(EN_US_DEFAULT_TEXTS["common.password"], "ValidPass123");
  fill(EN_US_DEFAULT_TEXTS["auth.signup.reenter_password"], "ValidPass123");
  choose(languageSelect, 1);
  flush();
  const form = container.querySelector("form");
  if (!form) throw new Error("the signup form is missing");
  fireEvent.submit(form);
};

describe("signup subdivision follows the country", () => {
  beforeEach(() => {
    for (const mock of Object.values(api)) mock.mockReset();
    api.countryList.mockResolvedValue(
      answer({ countries: [country(KOREA, "Korea"), country(UNITED_STATES, "United States")] }),
    );
    api.languageList.mockResolvedValue(
      answer([{ language_code: 1, language_eng_name: "English" }]),
    );
    api.countrySubdivisions.mockImplementation(async (code: number) =>
      answer(SUBDIVISIONS[code] ?? []),
    );
    api.signup.mockResolvedValue(answer({ user_id: "new" }));
  });

  afterEach(() => cleanup());

  it("does not submit the previous country's subdivision", async () => {
    const { container } = render(() => <SignupPage />);
    const { countrySelect, languageSelect, subdivisionSelect } = selects(container);
    await waitFor(() => expect(optionValues(countrySelect)).toContain(String(KOREA)));

    choose(countrySelect, KOREA);
    await waitFor(() => expect(optionValues(subdivisionSelect)).toContain(String(SEOUL)));
    choose(subdivisionSelect, SEOUL);
    await waitFor(() => expect(subdivisionSelect.value).toBe(String(SEOUL)));

    choose(countrySelect, UNITED_STATES);
    await waitFor(() => expect(optionValues(subdivisionSelect)).toContain(String(COLORADO)));
    expect(optionValues(subdivisionSelect)).not.toContain(String(SEOUL));
    expect(subdivisionSelect.value).toBe("");

    submit(container, languageSelect);

    await waitFor(() => expect(api.signup).toHaveBeenCalledTimes(1));
    expect(api.signup).toHaveBeenCalledWith(
      expect.objectContaining({ user_country: UNITED_STATES, user_subdivision: null }),
    );
  });

  it("submits a subdivision chosen for the current country", async () => {
    const { container } = render(() => <SignupPage />);
    const { countrySelect, languageSelect, subdivisionSelect } = selects(container);
    await waitFor(() => expect(optionValues(countrySelect)).toContain(String(KOREA)));
    choose(countrySelect, KOREA);
    await waitFor(() => expect(optionValues(subdivisionSelect)).toContain(String(SEOUL)));
    choose(subdivisionSelect, SEOUL);

    submit(container, languageSelect);

    await waitFor(() => expect(api.signup).toHaveBeenCalledTimes(1));
    expect(api.signup).toHaveBeenCalledWith(
      expect.objectContaining({ user_country: KOREA, user_subdivision: SEOUL }),
    );
  });

  it("keeps the latest country's list when an older response arrives last", async () => {
    let releaseKorea: (value: unknown) => void = () => {};
    api.countrySubdivisions.mockImplementation((code: number) =>
      code === KOREA
        ? new Promise((resolve) => (releaseKorea = resolve))
        : Promise.resolve(answer(SUBDIVISIONS[code] ?? [])),
    );
    const { container } = render(() => <SignupPage />);
    const { countrySelect, subdivisionSelect } = selects(container);
    await waitFor(() => expect(optionValues(countrySelect)).toContain(String(KOREA)));

    choose(countrySelect, KOREA);
    await waitFor(() => expect(api.countrySubdivisions).toHaveBeenCalledWith(KOREA));
    choose(countrySelect, UNITED_STATES);
    await waitFor(() => expect(optionValues(subdivisionSelect)).toContain(String(COLORADO)));

    releaseKorea(answer(SUBDIVISIONS[KOREA]));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(optionValues(subdivisionSelect)).toEqual(["", String(COLORADO)]);
  });
});
