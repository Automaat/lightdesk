export async function request(url: string, body?: object | File) {
  const res = await fetch(
    url,
    body
      ? {
          method: "POST",
          headers: {
            "X-Lightdesk": "1",
            "Content-Type":
              body instanceof File ? "image/jpeg" : "application/json",
          },
          body: body instanceof File ? body : JSON.stringify(body),
        }
      : {},
  );
  if (!res.ok) throw Error(await res.text());
  return res.json();
}
