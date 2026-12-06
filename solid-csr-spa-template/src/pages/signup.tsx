import { createSignal, createEffect, onSettled, Show, For } from "solid-js";
import { useNavigate } from "@solidjs/router";
import { authApi, dropdownApi } from "../services/all_api";
import type {
  IsoCountry,
  IsoCountrySubdivision,
  IsoLanguage,
  SignupRequest,
  SignupResponse,
} from "../generated";
import { pageStyles } from "../styles/pageStyles";
import { t } from "../state/i18n";
import { isolateAuto } from "../components/admin/operations/operationsFormat";
import { passwordProblem } from "../utils/passwordRules";

function SignupPage() {
  // ––––– form state (all dropdowns as strings!)
  const [userName, setUserName] = createSignal("");
  const [userEmail, setUserEmail] = createSignal("");
  const [userPassword, setUserPassword] = createSignal("");
  const [confirmPassword, setConfirmPassword] = createSignal(""); // NEW
  const [userCountry, setUserCountry] = createSignal("");
  const [userLanguage, setUserLanguage] = createSignal("");
  const [userSubdivision, setUserSubdivision] = createSignal("");

  // ––––– status flags
  const [loading, setLoading] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);
  const [success, setSuccess] = createSignal<SignupResponse | null>(null);

  // ––––– dropdown data
  const [countries, setCountries] = createSignal<
    ReadonlyArray<IsoCountry>
  >([]);
  const [languages, setLanguages] = createSignal<
    ReadonlyArray<IsoLanguage>
  >([]);
  const [subdivisions, setSubdivisions] = createSignal<
    ReadonlyArray<IsoCountrySubdivision>
  >([]);

  const navigate = useNavigate();

  // Derived helper: do the two passwords match (and are both non-empty)?
  const passwordsMismatch = () =>
    userPassword() !== "" &&
    confirmPassword() !== "" &&
    userPassword() !== confirmPassword();

  // ––––– fetch countries & languages once on mount
  onSettled(() => {
    dropdownApi
      .countryList()
      .then((res) => {
        const arr = Array.isArray(res.data?.countries)
          ? res.data.countries
          : [];
        setCountries(arr);
      })
      .catch(() => {});

    dropdownApi
      .languageList()
      .then((res) => {
        const arr = Array.isArray(res.data) ? res.data : [];
        setLanguages(arr);
      })
      .catch(() => {});
  });

  // ––––– whenever userCountry changes, fetch subdivisions
  // A subdivision belongs to one country. Changing the country drops the
  // choice and the list made for the previous one at once, so neither can be
  // submitted with the new country, and only the latest country's response
  // may fill the list.
  let subdivisionRequest = 0;
  createEffect(
    () => userCountry(),
    (cc) => {
      subdivisionRequest += 1;
      const request = subdivisionRequest;
      setUserSubdivision("");
      setSubdivisions([]);
      if (!cc) return;
      dropdownApi
        .countrySubdivisions(Number(cc))
        .then((res) => {
          if (request !== subdivisionRequest) return;
          setSubdivisions(Array.isArray(res.data) ? res.data : []);
        })
        .catch(() => {
          // The list stays empty; a subdivision is optional.
        });
    },
  );

  // ––––– on form submit
  const handleSubmit = async (e: Event) => {
    e.preventDefault();
    setError(null);
    setSuccess(null);

    if (
      !userName() ||
      !userEmail() ||
      !userPassword() ||
      !userCountry() ||
      !userLanguage()
    ) {
      setError(t("auth.signup.required_fields"));
      return;
    }

    // One text states every rule, so each kind of refusal shows it.
    if (passwordProblem(userPassword()) !== null) {
      setError(t("auth.signup.password_rules"));
      return;
    }

    if (passwordsMismatch()) {
      setError(t("auth.signup.password_mismatch"));
      return;
    }

    setLoading(true);
    const body = {
      user_name: userName(),
      user_email: userEmail(),
      user_password: userPassword(),
      user_country: Number(userCountry()),
      user_language: Number(userLanguage()),
      user_subdivision: userSubdivision() ? Number(userSubdivision()) : null,
    } satisfies SignupRequest;
    try {
      const res = await authApi.signup(body);
      if (res.success && res.data) {
        setSuccess(res.data);
      } else {
        setError(t("auth.signup.failed"));
      }
    } catch {
      setError(t("auth.signup.failed"));
    } finally {
      setLoading(false);
    }
  };

  // ––––– sort languages: primary first by language_code, rest alphabetically by language_eng_name
  const sortedLanguages = () => {
    const all = [...languages()];
    const cc = Number(userCountry());
    const country = countries().find((c) => Number(c.country_code) === cc);
    const primaryCode = Number(country?.country_primary_language);

    // pull out the primary (if any)
    const primary = all.find((l) => Number(l.language_code) === primaryCode);

    // sort the rest by english name A→Z
    const rest = all
      .filter((l) => Number(l.language_code) !== primaryCode)
      .sort((a, b) => {
        const na = (a.language_eng_name ?? "").toLowerCase();
        const nb = (b.language_eng_name ?? "").toLowerCase();
        return na.localeCompare(nb);
      });

    return primary ? [primary, ...rest] : rest;
  };

  // Left-to-right fields (email, password) keep their text direction, but in a right-to-left
  // form their text and placeholder sit against the end edge with the labels and selects.
  const fieldClasses = `${pageStyles.input} mb-4 rtl:text-right`;

  return (
    <div
      class={`${pageStyles.page} auth-page flex items-center justify-center px-6 py-10`}
    >
      <div class={`${pageStyles.card} auth-card w-full max-w-md p-8`}>
        <h2 class={`${pageStyles.titleSm} mb-6`}>{t("page.signup.title")}</h2>

        <Show
          when={!success()}
          fallback={
            <div class="text-center">
              <p class={`${pageStyles.alertSuccess} mb-4`}>
                {t("auth.signup.success")}
              </p>
              <button
                class={`${pageStyles.buttonPrimary} w-full py-2`}
                onClick={() => navigate("/login")}
              >
                {t("auth.signup.go_to_login")}
              </button>
            </div>
          }
        >
          <form onSubmit={handleSubmit}>
            <input
              class={fieldClasses}
              type="text"
              dir="auto"
              placeholder={t("common.username")}
              value={userName()}
              onInput={(e) => setUserName(e.currentTarget.value)}
              maxlength={20}
            />

            <input
              class={fieldClasses}
              type="email"
              dir="ltr"
              placeholder={t("common.email")}
              autocomplete="username email"
              value={userEmail()}
              onInput={(e) => setUserEmail(e.currentTarget.value)}
              maxlength={254}
            />

            <input
              class={fieldClasses}
              type="password"
              dir="ltr"
              placeholder={t("common.password")}
              autocomplete="new-password"
              value={userPassword()}
              onInput={(e) => setUserPassword(e.currentTarget.value)}
              required
              maxlength={128}
            />

            <input
              class={fieldClasses}
              type="password"
              dir="ltr"
              placeholder={t("auth.signup.reenter_password")}
              autocomplete="new-password"
              value={confirmPassword()}
              onInput={(e) => setConfirmPassword(e.currentTarget.value)}
              required
              maxlength={128}
              aria-invalid={passwordsMismatch() ? "true" : "false"}
            />

            <Show when={passwordsMismatch()}>
              <div class="mb-2 -mt-2 text-sm text-danger">
                {t("auth.signup.password_mismatch")}
              </div>
            </Show>

            <select
              class={pageStyles.select + " mb-4"}
              value={userCountry()}
              onInput={(e) => setUserCountry(e.currentTarget.value)}
              required
            >
              <option value="">{t("auth.signup.select_country")}</option>
              <For each={countries()}>{(c) => (
                <option value={c.country_code}>
                  {/* English names are isolated so trailing parentheses stay put in right-to-left lists. */}
                  {isolateAuto(`${c.country_flag ? c.country_flag + " " : ""}${c.country_eng_name}`)}
                </option>
              )}</For>
            </select>

            <select
              class={pageStyles.select + " mb-4"}
              value={userLanguage()}
              onInput={(e) => setUserLanguage(e.currentTarget.value)}
              required
            >
              <option value="">{t("auth.signup.select_language")}</option>
              <For each={sortedLanguages()}>{(l) => (
                <option value={l.language_code}>{isolateAuto(l.language_eng_name)}</option>
              )}</For>
            </select>

            <select
              class={`${pageStyles.select} mb-6`}
              value={userSubdivision()}
              onInput={(e) => setUserSubdivision(e.currentTarget.value)}
              disabled={!subdivisions().length}
            >
              <option value="">{t("auth.signup.no_subdivision")}</option>
              <For each={subdivisions()}>{(s) => (
                <option value={s.subdivision_id}>{isolateAuto(s.subdivision_name)}</option>
              )}</For>
            </select>

            <Show when={error()}>
              <div class={`${pageStyles.alertError} mb-4 text-center`}>
                {error()}
              </div>
            </Show>

            <button
              type="submit"
              disabled={loading() || passwordsMismatch()}
              class={`${pageStyles.buttonPrimary} w-full mb-3 py-3`}
            >
              {loading() ? t("auth.signup.loading") : t("page.signup.title")}
            </button>

            <button
              type="button"
              class={`${pageStyles.buttonSecondary} w-full py-3`}
              onClick={() => navigate("/login")}
            >
              {t("auth.signup.back_to_login")}
            </button>
          </form>
        </Show>
      </div>
    </div>
  );
}

export default SignupPage;
