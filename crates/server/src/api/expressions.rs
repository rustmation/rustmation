use rustmation_db::{PgPool, Uuid, runs};
use rustmation_expr::{FUNCTIONS, Scope, evaluate, is_template, referenced_nodes, render};
use serde_json::{Value, json};
use tonic::Status;

use super::{db_err, parse_id, pb};

pub fn catalog() -> pb::ListExpressionFunctionsResponse {
    pb::ListExpressionFunctionsResponse {
        functions: FUNCTIONS
            .iter()
            .map(|function| pb::ExpressionFunction {
                name: function.name.into(),
                signature: function.signature.into(),
                description: function.description.into(),
                group: function.group.into(),
            })
            .collect(),
    }
}

pub async fn preview(
    pool: &PgPool,
    tenant: Uuid,
    request: pb::PreviewExpressionRequest,
) -> Result<pb::PreviewExpressionResponse, Status> {
    if request.expression.len() > 16_384 {
        return Err(Status::invalid_argument("expression exceeds 16 KiB"));
    }
    let mut run_input = Value::Null;
    let mut sample = json!({});
    let mut outputs = None;
    let variables;
    let templated = is_template(&request.expression);
    if !request.run_id.is_empty() {
        let id = parse_id(&request.run_id)?;
        let run = runs::get(pool, tenant, id)
            .await
            .map_err(db_err)?
            .ok_or_else(|| Status::not_found("run not found"))?;
        let definition = &run.definition.0;
        variables = run.variables.0;
        if definition.node(&request.node_id).is_none() {
            return Err(Status::not_found("node not found in this run"));
        }
        run_input = runs::preview_run_input(pool, tenant, id)
            .await
            .map_err(db_err)?
            .map_or(Value::Null, |value| value.0);
        if request.node_id == run.summary.trigger_node.unwrap_or_default() {
            sample = match &run_input {
                Value::Array(values) => values.first().cloned().unwrap_or_else(|| json!({})),
                value => value.clone(),
            };
        } else {
            for edge in definition.incoming(&request.node_id) {
                if let Some(item) =
                    runs::preview_item(pool, tenant, id, &edge.from, &edge.from_port)
                        .await
                        .map_err(db_err)?
                {
                    sample = item.0;
                    break;
                }
            }
        }
        let source = if templated {
            request.expression.clone()
        } else {
            format!("{{{{ {} }}}}", request.expression)
        };
        outputs = Some(
            runs::expression_outputs(pool, tenant, id, referenced_nodes(&Value::String(source)))
                .await
                .map_err(db_err)?,
        );
    } else {
        variables = rustmation_app::environments::values(
            pool,
            tenant,
            (!request.environment.is_empty()).then_some(request.environment.as_str()),
        )
        .await
        .map_err(super::app_err)?;
    }
    let items = [sample];
    let mut scope = Scope::bare(&request.run_id, &run_input).item(&items[0], &items, 0);
    scope.node_outputs = outputs.as_ref();
    scope.variables = &variables;
    let result = if templated {
        render(&request.expression, &scope)
    } else {
        evaluate(&request.expression, &scope)
    }
    .map_err(|error| Status::invalid_argument(error.to_string()))?;
    let result_json = result.to_string();
    if result_json.len() > 1024 * 1024 {
        return Err(Status::resource_exhausted("preview result exceeds 1 MiB"));
    }
    Ok(pb::PreviewExpressionResponse { result_json })
}
