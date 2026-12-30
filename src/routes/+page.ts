import { redirect } from "@sveltejs/kit";

/** General is the home page; the old Overview is gone. */
export function load() {
  redirect(307, "/general");
}
