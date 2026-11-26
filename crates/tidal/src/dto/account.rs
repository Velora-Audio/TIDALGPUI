//! Os DTOs da conta (`v1/sessions`, `v1/users/{id}`,
//! `v1/users/{id}/subscription`) e a conversão para o `model`.

use tidalgpui_model as model;

/// O `v1/sessions`: quem o token representa e onde a conta mora.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct SessionDto {
    pub user_id: u64,
    pub country_code: Option<String>,
}

impl SessionDto {
    pub(crate) fn into_info(self) -> crate::account::SessionInfo {
        crate::account::SessionInfo {
            user_id: self.user_id,
            country_code: text(&self.country_code).unwrap_or_default().to_string(),
        }
    }
}

/// O `v1/users/{id}`: a conta do usuário logado.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct UserDto {
    pub id: u64,
    pub username: Option<String>,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub email: Option<String>,
    pub country_code: Option<String>,
    pub picture: Option<String>,
}

impl UserDto {
    /// O nome para mostrar: primeiro + último (um dos dois vale sozinho),
    /// senão o `username`, senão o e-mail antes do `@`.
    fn display_name(&self) -> String {
        let first = text(&self.first_name);
        let last = text(&self.last_name);
        let named = match (first, last) {
            (Some(first), Some(last)) => Some(format!("{first} {last}")),
            (Some(one), None) | (None, Some(one)) => Some(one.to_string()),
            (None, None) => None,
        };
        named
            .or_else(|| text(&self.username).map(str::to_string))
            .or_else(|| {
                text(&self.email)
                    .and_then(|email| email.split('@').next())
                    .filter(|name| !name.is_empty())
                    .map(str::to_string)
            })
            .unwrap_or_default()
    }

    /// O usuário do `model`; sem `countryCode` no JSON, vale o país da
    /// sessão.
    pub(crate) fn into_user(self, session_country: &str) -> model::User {
        model::User {
            id: model::UserId(self.id),
            name: self.display_name(),
            picture: text(&self.picture).map(|uuid| model::Image(uuid.to_string())),
            country_code: text(&self.country_code)
                .map(str::to_string)
                .unwrap_or_else(|| session_country.to_string()),
        }
    }
}

/// O `v1/users/{id}/subscription`: o plano da conta.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct SubscriptionDto {
    pub status: Option<String>,
    pub valid_until: Option<String>,
    pub subscription: Option<SubscriptionPlanDto>,
    pub highest_sound_quality: Option<String>,
}

impl SubscriptionDto {
    pub(crate) fn into_subscription(self) -> model::Subscription {
        model::Subscription {
            kind: self
                .subscription
                .as_ref()
                .and_then(|plan| text(&plan.kind))
                .unwrap_or_default()
                .to_string(),
            status: text(&self.status).unwrap_or_default().to_string(),
            valid_until: text(&self.valid_until).map(str::to_string),
            highest_quality: text(&self.highest_sound_quality)
                .and_then(model::AudioQuality::from_api),
        }
    }
}

/// O plano dentro da resposta (`subscription.type`).
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
pub(crate) struct SubscriptionPlanDto {
    #[serde(rename = "type")]
    pub kind: Option<String>,
}

/// Texto presente e não vazio (aparado).
fn text(value: &Option<String>) -> Option<&str> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_name_falls_back_to_username_then_email() {
        let dto: UserDto =
            serde_json::from_str(r#"{"username":"maria","email":"maria@exemplo.invalid"}"#)
                .expect("com username");
        assert_eq!(dto.display_name(), "maria");

        let dto: UserDto =
            serde_json::from_str(r#"{"email":"joao.silva@exemplo.invalid"}"#).expect("só email");
        assert_eq!(dto.display_name(), "joao.silva");
    }

    #[test]
    fn user_name_uses_one_name_when_the_other_is_missing() {
        let dto: UserDto = serde_json::from_str(r#"{"firstName":"Ada"}"#).expect("só primeiro");
        assert_eq!(dto.display_name(), "Ada");

        let dto: UserDto = serde_json::from_str(r#"{"lastName":"Lovelace"}"#).expect("só último");
        assert_eq!(dto.display_name(), "Lovelace");

        // Vazios valem ausentes.
        let dto: UserDto =
            serde_json::from_str(r#"{"firstName":"  ","lastName":""}"#).expect("nomes em branco");
        assert_eq!(dto.display_name(), "");
    }

    #[test]
    fn user_country_falls_back_to_the_session_country() {
        let dto: UserDto =
            serde_json::from_str(r#"{"id":7,"username":"maria"}"#).expect("sem país");
        let user = dto.into_user("NO");
        assert_eq!(user.id, model::UserId(7));
        assert_eq!(user.country_code, "NO");
        assert_eq!(user.picture, None);

        // O `countryCode` do usuário ganha do da sessão.
        let dto: UserDto =
            serde_json::from_str(r#"{"id":7,"countryCode":"BR"}"#).expect("com país");
        assert_eq!(dto.into_user("NO").country_code, "BR");
    }

    #[test]
    fn subscription_without_plan_is_empty() {
        let dto: SubscriptionDto = serde_json::from_str(r#"{}"#).expect("vazio");
        let subscription = dto.into_subscription();
        assert_eq!(subscription.kind, "");
        assert_eq!(subscription.status, "");
        assert_eq!(subscription.valid_until, None);
        assert_eq!(subscription.highest_quality, None);

        // Qualidade desconhecida vira `None`, não erro.
        let dto: SubscriptionDto =
            serde_json::from_str(r#"{"highestSoundQuality":"qualquer"}"#).expect("qualidade");
        assert_eq!(dto.into_subscription().highest_quality, None);
    }
}
