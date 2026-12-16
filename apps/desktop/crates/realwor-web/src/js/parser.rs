//! Recursive-descent JavaScript parser for the Realwor engine.
//!
//! The supported grammar is intentionally explicit: declarations, blocks,
//! if/while/for, break/continue, functions and arrows, return, calls, member
//! access, arrays, object literals, try/catch/throw, switch and
//! unary/binary/update/assignment expressions.

use super::ast::{
    ArrowBody, AssignmentOp, BinaryOp, Expression, ObjectProperty, Program, Statement, SwitchCase,
    TemplatePart, UnaryOp, UpdateOp, VariableDeclarator, VariableKind,
};
use super::lexer::{
    skip_template_expression, tokenize, JsError, Keyword, Punctuator, Token, TokenKind,
};

/// Parse a JavaScript program.
pub fn parse_program(source: &str) -> Result<Program, JsError> {
    let tokens = tokenize(source)?;
    Parser::new(tokens).parse_program()
}

struct Parser {
    tokens: Vec<Token>,
    index: usize,
}

impl Parser {
    fn new(tokens: Vec<Token>) -> Self {
        Self { tokens, index: 0 }
    }

    fn parse_program(mut self) -> Result<Program, JsError> {
        let mut body = Vec::new();
        while !self.is_end() {
            body.push(self.parse_statement()?);
        }
        Ok(Program { body })
    }

    fn current(&self) -> &Token {
        self.tokens
            .get(self.index)
            .unwrap_or_else(|| self.tokens.last().expect("token stream has End"))
    }

    fn token_kind_at(&self, offset: usize) -> Option<&TokenKind> {
        self.tokens.get(offset).map(|token| &token.kind)
    }

    fn is_end(&self) -> bool {
        matches!(self.current().kind, TokenKind::End)
    }

    fn advance(&mut self) -> Token {
        let token = self.current().clone();
        if !matches!(token.kind, TokenKind::End) {
            self.index += 1;
        }
        token
    }

    fn error(&self, message: impl Into<String>) -> JsError {
        JsError::new(message, self.current().span.start)
    }

    fn check_keyword(&self, keyword: Keyword) -> bool {
        matches!(self.current().kind, TokenKind::Keyword(actual) if actual == keyword)
    }

    fn eat_keyword(&mut self, keyword: Keyword) -> bool {
        if self.check_keyword(keyword) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect_keyword(&mut self, keyword: Keyword) -> Result<(), JsError> {
        if self.eat_keyword(keyword) {
            Ok(())
        } else {
            Err(self.error(format!("expected keyword {keyword:?}")))
        }
    }

    fn check_punct(&self, punctuator: Punctuator) -> bool {
        matches!(self.current().kind, TokenKind::Punctuator(actual) if actual == punctuator)
    }

    fn eat_punct(&mut self, punctuator: Punctuator) -> bool {
        if self.check_punct(punctuator) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect_punct(&mut self, punctuator: Punctuator) -> Result<(), JsError> {
        if self.eat_punct(punctuator) {
            Ok(())
        } else {
            Err(self.error(format!("expected punctuator {punctuator:?}")))
        }
    }

    fn expect_identifier(&mut self) -> Result<String, JsError> {
        match self.current().kind.clone() {
            TokenKind::Identifier(name) => {
                self.advance();
                Ok(name)
            }
            _ => Err(self.error("expected identifier")),
        }
    }

    /// Property names after `.` or in object literals may be reserved words.
    fn expect_property_name(&mut self) -> Result<String, JsError> {
        match self.current().kind.clone() {
            TokenKind::Identifier(name) => {
                self.advance();
                Ok(name)
            }
            TokenKind::Keyword(keyword) => {
                self.advance();
                Ok(keyword_name(keyword).to_string())
            }
            _ => Err(self.error("expected property name")),
        }
    }

    fn parse_statement(&mut self) -> Result<Statement, JsError> {
        if self.check_keyword(Keyword::Var)
            || self.check_keyword(Keyword::Let)
            || self.check_keyword(Keyword::Const)
        {
            return self.parse_variable_declaration();
        }
        if self.check_keyword(Keyword::If) {
            return self.parse_if_statement();
        }
        if self.check_keyword(Keyword::While) {
            return self.parse_while_statement();
        }
        if self.check_keyword(Keyword::For) {
            return self.parse_for_statement();
        }
        if self.check_keyword(Keyword::Function) {
            return self.parse_function_declaration();
        }
        if self.check_keyword(Keyword::Return) {
            return self.parse_return_statement();
        }
        if self.check_keyword(Keyword::Break) {
            self.advance();
            self.consume_statement_end()?;
            return Ok(Statement::Break);
        }
        if self.check_keyword(Keyword::Continue) {
            self.advance();
            self.consume_statement_end()?;
            return Ok(Statement::Continue);
        }
        if self.check_keyword(Keyword::Throw) {
            self.advance();
            let value = self.parse_expression()?;
            self.consume_statement_end()?;
            return Ok(Statement::Throw(value));
        }
        if self.check_keyword(Keyword::Try) {
            return self.parse_try_statement();
        }
        if self.check_keyword(Keyword::Switch) {
            return self.parse_switch_statement();
        }
        if self.check_punct(Punctuator::LeftBrace) {
            return Ok(Statement::Block(self.parse_block()?));
        }
        if self.check_punct(Punctuator::Semicolon) {
            self.advance();
            return Ok(Statement::Empty);
        }
        let expression = self.parse_expression()?;
        self.consume_statement_end()?;
        Ok(Statement::Expression(expression))
    }

    fn parse_variable_declaration(&mut self) -> Result<Statement, JsError> {
        let declaration = self.parse_variable_declaration_inner()?;
        self.consume_statement_end()?;
        Ok(declaration)
    }

    /// Parse `var/let/const name [= init], ...` without consuming the trailing
    /// semicolon (used for `for` loop initializers).
    fn parse_variable_declaration_inner(&mut self) -> Result<Statement, JsError> {
        let keyword = match &self.current().kind {
            TokenKind::Keyword(keyword) => *keyword,
            _ => unreachable!("caller checked variable keyword"),
        };
        self.advance();
        let kind = match keyword {
            Keyword::Var => VariableKind::Var,
            Keyword::Let => VariableKind::Let,
            Keyword::Const => VariableKind::Const,
            _ => unreachable!("caller checked variable keyword"),
        };
        let mut declarations = Vec::new();
        loop {
            let name = self.expect_identifier()?;
            let init = if self.eat_punct(Punctuator::Assign) {
                Some(self.parse_assignment()?)
            } else {
                None
            };
            declarations.push(VariableDeclarator { name, init });
            if !self.eat_punct(Punctuator::Comma) {
                break;
            }
        }
        Ok(Statement::VariableDeclaration { kind, declarations })
    }

    fn parse_if_statement(&mut self) -> Result<Statement, JsError> {
        self.expect_keyword(Keyword::If)?;
        self.expect_punct(Punctuator::LeftParen)?;
        let test = self.parse_expression()?;
        self.expect_punct(Punctuator::RightParen)?;
        let consequent = Box::new(self.parse_statement()?);
        let alternate = if self.eat_keyword(Keyword::Else) {
            Some(Box::new(self.parse_statement()?))
        } else {
            None
        };
        Ok(Statement::If {
            test,
            consequent,
            alternate,
        })
    }

    fn parse_while_statement(&mut self) -> Result<Statement, JsError> {
        self.expect_keyword(Keyword::While)?;
        self.expect_punct(Punctuator::LeftParen)?;
        let test = self.parse_expression()?;
        self.expect_punct(Punctuator::RightParen)?;
        let body = Box::new(self.parse_statement()?);
        Ok(Statement::While { test, body })
    }

    fn parse_for_statement(&mut self) -> Result<Statement, JsError> {
        self.expect_keyword(Keyword::For)?;
        self.expect_punct(Punctuator::LeftParen)?;

        // Look ahead for `for (let x of xs)` / `for (x in obj)` forms without
        // committing to them; fall back to the C-style header otherwise.
        let save = self.index;
        let kind = if self.check_keyword(Keyword::Var) {
            self.advance();
            Some(VariableKind::Var)
        } else if self.check_keyword(Keyword::Let) {
            self.advance();
            Some(VariableKind::Let)
        } else if self.check_keyword(Keyword::Const) {
            self.advance();
            Some(VariableKind::Const)
        } else {
            None
        };
        if let TokenKind::Identifier(name) = self.current().kind.clone() {
            self.advance();
            if self.eat_keyword(Keyword::Of) {
                let iterable = self.parse_expression()?;
                self.expect_punct(Punctuator::RightParen)?;
                let body = Box::new(self.parse_statement()?);
                return Ok(Statement::ForOf {
                    kind,
                    name,
                    iterable,
                    body,
                });
            }
            if self.eat_keyword(Keyword::In) {
                let object = self.parse_expression()?;
                self.expect_punct(Punctuator::RightParen)?;
                let body = Box::new(self.parse_statement()?);
                return Ok(Statement::ForIn {
                    kind,
                    name,
                    object,
                    body,
                });
            }
        }
        self.index = save;

        let init = if self.eat_punct(Punctuator::Semicolon) {
            None
        } else if self.check_keyword(Keyword::Var)
            || self.check_keyword(Keyword::Let)
            || self.check_keyword(Keyword::Const)
        {
            let declaration = self.parse_variable_declaration_inner()?;
            self.expect_punct(Punctuator::Semicolon)?;
            Some(Box::new(declaration))
        } else {
            let expression = self.parse_expression()?;
            self.expect_punct(Punctuator::Semicolon)?;
            Some(Box::new(Statement::Expression(expression)))
        };
        let test = if self.check_punct(Punctuator::Semicolon) {
            None
        } else {
            Some(self.parse_expression()?)
        };
        self.expect_punct(Punctuator::Semicolon)?;
        let update = if self.check_punct(Punctuator::RightParen) {
            None
        } else {
            Some(self.parse_expression()?)
        };
        self.expect_punct(Punctuator::RightParen)?;
        let body = Box::new(self.parse_statement()?);
        Ok(Statement::For {
            init,
            test,
            update,
            body,
        })
    }

    fn parse_function_declaration(&mut self) -> Result<Statement, JsError> {
        self.expect_keyword(Keyword::Function)?;
        let name = self.expect_identifier()?;
        let (params, body) = self.parse_function_parameters_and_body()?;
        Ok(Statement::FunctionDeclaration { name, params, body })
    }

    fn parse_function_parameters_and_body(
        &mut self,
    ) -> Result<(Vec<String>, Vec<Statement>), JsError> {
        self.expect_punct(Punctuator::LeftParen)?;
        let mut params = Vec::new();
        if !self.check_punct(Punctuator::RightParen) {
            loop {
                params.push(self.expect_identifier()?);
                if !self.eat_punct(Punctuator::Comma) {
                    break;
                }
            }
        }
        self.expect_punct(Punctuator::RightParen)?;
        let body = self.parse_block()?;
        Ok((params, body))
    }

    fn parse_return_statement(&mut self) -> Result<Statement, JsError> {
        self.expect_keyword(Keyword::Return)?;
        let value = if self.check_punct(Punctuator::Semicolon)
            || self.check_punct(Punctuator::RightBrace)
            || self.is_end()
        {
            None
        } else {
            Some(self.parse_expression()?)
        };
        self.consume_statement_end()?;
        Ok(Statement::Return(value))
    }

    fn parse_try_statement(&mut self) -> Result<Statement, JsError> {
        self.expect_keyword(Keyword::Try)?;
        let block = self.parse_block()?;
        let mut param = None;
        let mut handler = None;
        if self.eat_keyword(Keyword::Catch) {
            if self.eat_punct(Punctuator::LeftParen) {
                param = Some(self.expect_identifier()?);
                self.expect_punct(Punctuator::RightParen)?;
            }
            handler = Some(self.parse_block()?);
        }
        let finalizer = if self.eat_keyword(Keyword::Finally) {
            Some(self.parse_block()?)
        } else {
            None
        };
        if handler.is_none() && finalizer.is_none() {
            return Err(self.error("try requires catch or finally"));
        }
        Ok(Statement::Try {
            block,
            param,
            handler,
            finalizer,
        })
    }

    fn parse_switch_statement(&mut self) -> Result<Statement, JsError> {
        self.expect_keyword(Keyword::Switch)?;
        self.expect_punct(Punctuator::LeftParen)?;
        let discriminant = self.parse_expression()?;
        self.expect_punct(Punctuator::RightParen)?;
        self.expect_punct(Punctuator::LeftBrace)?;
        let mut cases = Vec::new();
        while !self.check_punct(Punctuator::RightBrace) {
            if self.is_end() {
                return Err(self.error("unterminated switch"));
            }
            let test = if self.eat_keyword(Keyword::Case) {
                let test = self.parse_expression()?;
                self.expect_punct(Punctuator::Colon)?;
                Some(test)
            } else if self.eat_keyword(Keyword::Default) {
                self.expect_punct(Punctuator::Colon)?;
                None
            } else {
                return Err(self.error("expected case or default"));
            };
            let mut consequent = Vec::new();
            while !self.check_punct(Punctuator::RightBrace)
                && !self.check_keyword(Keyword::Case)
                && !self.check_keyword(Keyword::Default)
                && !self.is_end()
            {
                consequent.push(self.parse_statement()?);
            }
            cases.push(SwitchCase { test, consequent });
        }
        self.expect_punct(Punctuator::RightBrace)?;
        Ok(Statement::Switch {
            discriminant,
            cases,
        })
    }

    fn parse_block(&mut self) -> Result<Vec<Statement>, JsError> {
        self.expect_punct(Punctuator::LeftBrace)?;
        let mut statements = Vec::new();
        while !self.check_punct(Punctuator::RightBrace) {
            if self.is_end() {
                return Err(self.error("unterminated block"));
            }
            statements.push(self.parse_statement()?);
        }
        self.expect_punct(Punctuator::RightBrace)?;
        Ok(statements)
    }

    fn consume_statement_end(&mut self) -> Result<(), JsError> {
        if self.eat_punct(Punctuator::Semicolon) {
            return Ok(());
        }
        if self.is_end()
            || self.check_punct(Punctuator::RightBrace)
            || self.check_keyword(Keyword::Else)
            || self.check_keyword(Keyword::Case)
            || self.check_keyword(Keyword::Default)
            || self.check_keyword(Keyword::Catch)
            || self.check_keyword(Keyword::Finally)
        {
            return Ok(());
        }
        Err(self.error("expected ';' after statement"))
    }

    fn parse_expression(&mut self) -> Result<Expression, JsError> {
        self.parse_assignment()
    }

    fn parse_assignment(&mut self) -> Result<Expression, JsError> {
        if let Some(arrow) = self.try_parse_arrow()? {
            return Ok(arrow);
        }
        let left = self.parse_binary(0)?;
        let Some(op) = assignment_operator(&self.current().kind) else {
            return Ok(left);
        };
        self.advance();
        let value = self.parse_assignment()?;
        if !matches!(left, Expression::Identifier(_) | Expression::Member { .. }) {
            return Err(self.error("invalid assignment target"));
        }
        Ok(Expression::Assignment {
            op,
            target: Box::new(left),
            value: Box::new(value),
        })
    }

    /// Attempt to parse `x => ...`, `() => ...` or `(a, b) => ...`. Returns
    /// `None` without consuming tokens when the lookahead is not an arrow.
    fn try_parse_arrow(&mut self) -> Result<Option<Expression>, JsError> {
        if let TokenKind::Identifier(name) = self.current().kind.clone() {
            if matches!(
                self.token_kind_at(self.index + 1),
                Some(TokenKind::Punctuator(Punctuator::Arrow))
            ) {
                self.advance();
                self.advance();
                let body = self.parse_arrow_body()?;
                return Ok(Some(Expression::Arrow {
                    params: vec![name],
                    body,
                }));
            }
            return Ok(None);
        }
        if !self.check_punct(Punctuator::LeftParen) {
            return Ok(None);
        }
        // Scan a candidate parameter list: (), (a), (a, b), (a, b,) followed
        // directly by `=>`. Anything else is an ordinary parenthesized
        // expression and is left for parse_primary.
        let mut i = self.index + 1;
        let mut params = Vec::new();
        let valid = loop {
            match self.token_kind_at(i) {
                Some(TokenKind::Punctuator(Punctuator::RightParen)) if params.is_empty() => {
                    i += 1;
                    break true;
                }
                Some(TokenKind::Identifier(name)) => {
                    let name = name.clone();
                    i += 1;
                    match self.token_kind_at(i) {
                        Some(TokenKind::Punctuator(Punctuator::RightParen)) => {
                            params.push(name);
                            i += 1;
                            break true;
                        }
                        Some(TokenKind::Punctuator(Punctuator::Comma)) => {
                            params.push(name);
                            i += 1;
                            // Allow a trailing comma before `)`.
                            if matches!(
                                self.token_kind_at(i),
                                Some(TokenKind::Punctuator(Punctuator::RightParen))
                            ) {
                                i += 1;
                                break true;
                            }
                        }
                        _ => break false,
                    }
                }
                _ => break false,
            }
        };
        if !valid
            || !matches!(
                self.token_kind_at(i),
                Some(TokenKind::Punctuator(Punctuator::Arrow))
            )
        {
            return Ok(None);
        }
        self.index = i + 1;
        let body = self.parse_arrow_body()?;
        Ok(Some(Expression::Arrow { params, body }))
    }

    fn parse_arrow_body(&mut self) -> Result<ArrowBody, JsError> {
        if self.check_punct(Punctuator::LeftBrace) {
            Ok(ArrowBody::Block(self.parse_block()?))
        } else {
            Ok(ArrowBody::Expression(Box::new(self.parse_assignment()?)))
        }
    }

    fn parse_binary(&mut self, min_precedence: u8) -> Result<Expression, JsError> {
        let mut left = self.parse_unary()?;
        loop {
            let Some((op, precedence)) = binary_operator(&self.current().kind) else {
                break;
            };
            if precedence < min_precedence {
                break;
            }
            self.advance();
            let right = self.parse_binary(precedence + 1)?;
            left = Expression::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expression, JsError> {
        let op = match &self.current().kind {
            TokenKind::Punctuator(Punctuator::Bang) => Some(UnaryOp::Not),
            TokenKind::Punctuator(Punctuator::Minus) => Some(UnaryOp::Negate),
            TokenKind::Punctuator(Punctuator::Plus) => Some(UnaryOp::Plus),
            TokenKind::Keyword(Keyword::Delete) => Some(UnaryOp::Delete),
            TokenKind::Keyword(Keyword::Typeof) => Some(UnaryOp::Typeof),
            _ => None,
        };
        if let Some(op) = op {
            self.advance();
            let argument = self.parse_unary()?;
            if matches!(op, UnaryOp::Delete)
                && !matches!(
                    argument,
                    Expression::Identifier(_) | Expression::Member { .. }
                )
            {
                return Err(self.error("invalid delete target"));
            }
            return Ok(Expression::Unary {
                op,
                argument: Box::new(argument),
            });
        }
        let update = match &self.current().kind {
            TokenKind::Punctuator(Punctuator::PlusPlus) => Some(UpdateOp::Increment),
            TokenKind::Punctuator(Punctuator::MinusMinus) => Some(UpdateOp::Decrement),
            _ => None,
        };
        if let Some(op) = update {
            self.advance();
            let argument = self.parse_unary()?;
            if !matches!(
                argument,
                Expression::Identifier(_) | Expression::Member { .. }
            ) {
                return Err(self.error("invalid update target"));
            }
            return Ok(Expression::Update {
                op,
                prefix: true,
                argument: Box::new(argument),
            });
        }
        self.parse_postfix()
    }

    fn parse_postfix(&mut self) -> Result<Expression, JsError> {
        let expression = if self.check_keyword(Keyword::New) {
            self.parse_new_expression()?
        } else {
            self.parse_primary()?
        };
        self.parse_postfix_tail(expression)
    }

    fn parse_new_expression(&mut self) -> Result<Expression, JsError> {
        self.expect_keyword(Keyword::New)?;
        let mut callee = if self.check_keyword(Keyword::New) {
            self.parse_new_expression()?
        } else {
            self.parse_primary()?
        };
        loop {
            if self.eat_punct(Punctuator::Dot) {
                let property = self.expect_property_name()?;
                callee = Expression::Member {
                    object: Box::new(callee),
                    property: Box::new(Expression::Identifier(property)),
                    computed: false,
                };
            } else if self.eat_punct(Punctuator::LeftBracket) {
                let property = self.parse_expression()?;
                self.expect_punct(Punctuator::RightBracket)?;
                callee = Expression::Member {
                    object: Box::new(callee),
                    property: Box::new(property),
                    computed: true,
                };
            } else {
                break;
            }
        }
        let mut arguments = Vec::new();
        if self.eat_punct(Punctuator::LeftParen) {
            if !self.check_punct(Punctuator::RightParen) {
                loop {
                    arguments.push(self.parse_expression()?);
                    if !self.eat_punct(Punctuator::Comma) {
                        break;
                    }
                }
            }
            self.expect_punct(Punctuator::RightParen)?;
        }
        Ok(Expression::New {
            callee: Box::new(callee),
            arguments,
        })
    }

    fn parse_postfix_tail(&mut self, mut expression: Expression) -> Result<Expression, JsError> {
        loop {
            if self.eat_punct(Punctuator::Dot) {
                let property = self.expect_property_name()?;
                expression = Expression::Member {
                    object: Box::new(expression),
                    property: Box::new(Expression::Identifier(property)),
                    computed: false,
                };
            } else if self.eat_punct(Punctuator::LeftBracket) {
                let property = self.parse_expression()?;
                self.expect_punct(Punctuator::RightBracket)?;
                expression = Expression::Member {
                    object: Box::new(expression),
                    property: Box::new(property),
                    computed: true,
                };
            } else if self.eat_punct(Punctuator::LeftParen) {
                let mut arguments = Vec::new();
                if !self.check_punct(Punctuator::RightParen) {
                    loop {
                        arguments.push(self.parse_expression()?);
                        if !self.eat_punct(Punctuator::Comma) {
                            break;
                        }
                    }
                }
                self.expect_punct(Punctuator::RightParen)?;
                expression = Expression::Call {
                    callee: Box::new(expression),
                    arguments,
                };
            } else if self.check_punct(Punctuator::PlusPlus)
                || self.check_punct(Punctuator::MinusMinus)
            {
                let op = if self.check_punct(Punctuator::PlusPlus) {
                    UpdateOp::Increment
                } else {
                    UpdateOp::Decrement
                };
                if !matches!(
                    expression,
                    Expression::Identifier(_) | Expression::Member { .. }
                ) {
                    return Err(self.error("invalid update target"));
                }
                self.advance();
                expression = Expression::Update {
                    op,
                    prefix: false,
                    argument: Box::new(expression),
                };
                break;
            } else {
                break;
            }
        }
        Ok(expression)
    }

    fn parse_primary(&mut self) -> Result<Expression, JsError> {
        match self.current().kind.clone() {
            TokenKind::Number(value) => {
                self.advance();
                Ok(Expression::Number(value))
            }
            TokenKind::String(value) => {
                self.advance();
                Ok(Expression::String(value))
            }
            TokenKind::Template(raw) => {
                self.advance();
                Ok(Expression::Template(parse_template_parts(&raw)?))
            }
            TokenKind::Keyword(Keyword::True) => {
                self.advance();
                Ok(Expression::Boolean(true))
            }
            TokenKind::Keyword(Keyword::False) => {
                self.advance();
                Ok(Expression::Boolean(false))
            }
            TokenKind::Keyword(Keyword::Null) => {
                self.advance();
                Ok(Expression::Null)
            }
            TokenKind::Keyword(Keyword::This) => {
                self.advance();
                Ok(Expression::This)
            }
            TokenKind::Keyword(Keyword::Function) => {
                self.advance();
                let name = if matches!(self.current().kind, TokenKind::Identifier(_)) {
                    Some(self.expect_identifier()?)
                } else {
                    None
                };
                let (params, body) = self.parse_function_parameters_and_body()?;
                Ok(Expression::Function { name, params, body })
            }
            TokenKind::Identifier(name) => {
                self.advance();
                Ok(Expression::Identifier(name))
            }
            TokenKind::Punctuator(Punctuator::LeftParen) => {
                self.advance();
                let expression = self.parse_expression()?;
                self.expect_punct(Punctuator::RightParen)?;
                Ok(expression)
            }
            TokenKind::Punctuator(Punctuator::LeftBracket) => {
                self.advance();
                let mut elements = Vec::new();
                if !self.check_punct(Punctuator::RightBracket) {
                    loop {
                        elements.push(self.parse_expression()?);
                        if !self.eat_punct(Punctuator::Comma) {
                            break;
                        }
                        if self.check_punct(Punctuator::RightBracket) {
                            break;
                        }
                    }
                }
                self.expect_punct(Punctuator::RightBracket)?;
                Ok(Expression::Array(elements))
            }
            TokenKind::Punctuator(Punctuator::LeftBrace) => self.parse_object_literal(),
            _ => Err(self.error("unexpected token in expression")),
        }
    }

    fn parse_object_literal(&mut self) -> Result<Expression, JsError> {
        self.expect_punct(Punctuator::LeftBrace)?;
        let mut properties = Vec::new();
        while !self.check_punct(Punctuator::RightBrace) {
            let (key, is_identifier) = match self.current().kind.clone() {
                TokenKind::Identifier(name) => {
                    self.advance();
                    (name, true)
                }
                TokenKind::String(text) => {
                    self.advance();
                    (text, false)
                }
                TokenKind::Number(value) => {
                    self.advance();
                    (number_property_key(value), false)
                }
                TokenKind::Keyword(keyword) => {
                    self.advance();
                    (keyword_name(keyword).to_string(), false)
                }
                _ => return Err(self.error("expected property name")),
            };
            let value = if self.eat_punct(Punctuator::Colon) {
                self.parse_assignment()?
            } else if self.check_punct(Punctuator::LeftParen) {
                // Method shorthand: `{ add(a, b) { return a + b; } }`.
                let (params, body) = self.parse_function_parameters_and_body()?;
                Expression::Function {
                    name: Some(key.clone()),
                    params,
                    body,
                }
            } else if is_identifier {
                // Property shorthand: `{ a }` means `{ a: a }`.
                Expression::Identifier(key.clone())
            } else {
                return Err(self.error("expected ':' after property name"));
            };
            properties.push(ObjectProperty { key, value });
            if !self.eat_punct(Punctuator::Comma) {
                break;
            }
            if self.check_punct(Punctuator::RightBrace) {
                break;
            }
        }
        self.expect_punct(Punctuator::RightBrace)?;
        Ok(Expression::Object(properties))
    }
}

fn keyword_name(keyword: Keyword) -> &'static str {
    match keyword {
        Keyword::Var => "var",
        Keyword::Let => "let",
        Keyword::Const => "const",
        Keyword::Function => "function",
        Keyword::Return => "return",
        Keyword::If => "if",
        Keyword::Else => "else",
        Keyword::While => "while",
        Keyword::For => "for",
        Keyword::Break => "break",
        Keyword::Continue => "continue",
        Keyword::Throw => "throw",
        Keyword::Try => "try",
        Keyword::Catch => "catch",
        Keyword::Finally => "finally",
        Keyword::Switch => "switch",
        Keyword::Case => "case",
        Keyword::Default => "default",
        Keyword::Delete => "delete",
        Keyword::Typeof => "typeof",
        Keyword::This => "this",
        Keyword::In => "in",
        Keyword::Of => "of",
        Keyword::New => "new",
        Keyword::True => "true",
        Keyword::False => "false",
        Keyword::Null => "null",
    }
}

fn number_property_key(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e21 {
        format!("{value:.0}")
    } else {
        format!("{value}")
    }
}

fn parse_expression_source(source: &str) -> Result<Expression, JsError> {
    let tokens = tokenize(source)?;
    let mut parser = Parser::new(tokens);
    let expression = parser.parse_assignment()?;
    if !parser.is_end() {
        return Err(parser.error("unexpected token in template expression"));
    }
    Ok(expression)
}

fn parse_template_parts(raw: &str) -> Result<Vec<TemplatePart>, JsError> {
    let mut parts = Vec::new();
    let mut text = String::new();
    let mut pos = 0usize;
    while pos < raw.len() {
        let ch = raw[pos..].chars().next().expect("position is in bounds");
        if ch == '\\' {
            pos += 1;
            let Some(escaped) = raw[pos..].chars().next() else {
                return Err(JsError::new(
                    "unterminated escape sequence in template literal",
                    pos,
                ));
            };
            pos += escaped.len_utf8();
            match escaped {
                'n' => text.push('\n'),
                'r' => text.push('\r'),
                't' => text.push('\t'),
                '\\' => text.push('\\'),
                '`' => text.push('`'),
                '$' => text.push('$'),
                '\'' => text.push('\''),
                '"' => text.push('"'),
                '0' => text.push('\0'),
                'u' => {
                    if pos + 4 > raw.len() {
                        return Err(JsError::new(
                            "invalid unicode escape in template literal",
                            pos,
                        ));
                    }
                    let hex = &raw[pos..pos + 4];
                    let code = u32::from_str_radix(hex, 16).map_err(|_| {
                        JsError::new("invalid unicode escape in template literal", pos)
                    })?;
                    text.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                    pos += 4;
                }
                '\n' => {}
                '\r' => {
                    if raw[pos..].starts_with('\n') {
                        pos += 1;
                    }
                }
                other => text.push(other),
            }
        } else if ch == '$' && raw[pos + 1..].starts_with('{') {
            if !text.is_empty() {
                parts.push(TemplatePart::Text(std::mem::take(&mut text)));
            }
            let expression_start = pos + 2;
            let expression_end = skip_template_expression(raw, expression_start)?;
            let source = &raw[expression_start..expression_end - 1];
            parts.push(TemplatePart::Expression(parse_expression_source(source)?));
            pos = expression_end;
        } else {
            text.push(ch);
            pos += ch.len_utf8();
        }
    }
    if !text.is_empty() {
        parts.push(TemplatePart::Text(text));
    }
    Ok(parts)
}

fn assignment_operator(kind: &TokenKind) -> Option<AssignmentOp> {
    Some(match kind {
        TokenKind::Punctuator(Punctuator::Assign) => AssignmentOp::Assign,
        TokenKind::Punctuator(Punctuator::PlusAssign) => AssignmentOp::AddAssign,
        TokenKind::Punctuator(Punctuator::MinusAssign) => AssignmentOp::SubtractAssign,
        TokenKind::Punctuator(Punctuator::StarAssign) => AssignmentOp::MultiplyAssign,
        TokenKind::Punctuator(Punctuator::SlashAssign) => AssignmentOp::DivideAssign,
        TokenKind::Punctuator(Punctuator::PercentAssign) => AssignmentOp::RemainderAssign,
        _ => return None,
    })
}

fn binary_operator(kind: &TokenKind) -> Option<(BinaryOp, u8)> {
    Some(match kind {
        TokenKind::Punctuator(Punctuator::OrOr) => (BinaryOp::Or, 1),
        TokenKind::Punctuator(Punctuator::AndAnd) => (BinaryOp::And, 2),
        TokenKind::Punctuator(Punctuator::Equal) => (BinaryOp::Equal, 3),
        TokenKind::Punctuator(Punctuator::NotEqual) => (BinaryOp::NotEqual, 3),
        TokenKind::Punctuator(Punctuator::StrictEqual) => (BinaryOp::StrictEqual, 3),
        TokenKind::Punctuator(Punctuator::StrictNotEqual) => (BinaryOp::StrictNotEqual, 3),
        TokenKind::Punctuator(Punctuator::Less) => (BinaryOp::Less, 4),
        TokenKind::Punctuator(Punctuator::LessEqual) => (BinaryOp::LessEqual, 4),
        TokenKind::Punctuator(Punctuator::Greater) => (BinaryOp::Greater, 4),
        TokenKind::Punctuator(Punctuator::GreaterEqual) => (BinaryOp::GreaterEqual, 4),
        TokenKind::Keyword(Keyword::In) => (BinaryOp::In, 4),
        TokenKind::Punctuator(Punctuator::Plus) => (BinaryOp::Add, 5),
        TokenKind::Punctuator(Punctuator::Minus) => (BinaryOp::Subtract, 5),
        TokenKind::Punctuator(Punctuator::Star) => (BinaryOp::Multiply, 6),
        TokenKind::Punctuator(Punctuator::Slash) => (BinaryOp::Divide, 6),
        TokenKind::Punctuator(Punctuator::Percent) => (BinaryOp::Remainder, 6),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_variable_declarations_and_precedence() {
        let program = parse_program("let x = 1 + 2 * 3; var y = x, z = true;").unwrap();
        assert_eq!(program.body.len(), 2);
        let Statement::VariableDeclaration { kind, declarations } = &program.body[0] else {
            panic!("expected variable declaration");
        };
        assert_eq!(*kind, VariableKind::Let);
        assert_eq!(declarations[0].name, "x");
        let Expression::Binary { op, right, .. } = declarations[0].init.as_ref().unwrap() else {
            panic!("expected binary expression");
        };
        assert_eq!(*op, BinaryOp::Add);
        assert!(matches!(
            right.as_ref(),
            Expression::Binary {
                op: BinaryOp::Multiply,
                ..
            }
        ));
    }

    #[test]
    fn parses_functions_calls_and_member_access() {
        let program =
            parse_program("function add(a, b) { return a + b; } let r = add(1, 2).toString;")
                .unwrap();
        let Statement::FunctionDeclaration { name, params, body } = &program.body[0] else {
            panic!("expected function declaration");
        };
        assert_eq!(name, "add");
        assert_eq!(params, &vec!["a".to_string(), "b".to_string()]);
        assert!(matches!(body[0], Statement::Return(Some(_))));
        let Statement::VariableDeclaration { declarations, .. } = &program.body[1] else {
            panic!("expected variable declaration");
        };
        assert!(matches!(
            declarations[0].init.as_ref().unwrap(),
            Expression::Member {
                computed: false,
                ..
            }
        ));
    }

    #[test]
    fn parses_control_flow_and_arrays() {
        let program =
            parse_program("while (x < 3) { x = x + 1; } if (x >= 3) y = [1, 2,]; else y = null;")
                .unwrap();
        assert!(matches!(program.body[0], Statement::While { .. }));
        assert!(matches!(
            program.body[1],
            Statement::If {
                alternate: Some(_),
                ..
            }
        ));
    }

    #[test]
    fn parses_for_loops_break_and_continue() {
        let program = parse_program(
            "for (let i = 0; i < 3; i++) { if (i === 1) { continue; } if (i === 2) break; } \
             for (var j = 0, k = 1; j < k; j += 1) { } for (;;) { break; }",
        )
        .unwrap();
        let Statement::For {
            init, test, update, ..
        } = &program.body[0]
        else {
            panic!("expected for statement");
        };
        assert!(matches!(
            init.as_deref(),
            Some(Statement::VariableDeclaration {
                kind: VariableKind::Let,
                ..
            })
        ));
        assert!(test.is_some());
        assert!(matches!(
            update,
            Some(Expression::Update {
                op: UpdateOp::Increment,
                prefix: false,
                ..
            })
        ));
        let Statement::For {
            init: Some(init), ..
        } = &program.body[1]
        else {
            panic!("expected second for statement");
        };
        assert!(matches!(
            init.as_ref(),
            Statement::VariableDeclaration {
                kind: VariableKind::Var,
                declarations,
            } if declarations.len() == 2
        ));
        assert!(matches!(program.body[2], Statement::For { test: None, .. }));
    }

    #[test]
    fn parses_for_of_and_for_in() {
        let program =
            parse_program("for (let x of items) { total += x; } for (const k in obj) {}").unwrap();
        assert!(matches!(
            program.body[0],
            Statement::ForOf {
                kind: Some(VariableKind::Let),
                ..
            }
        ));
        assert!(matches!(
            program.body[1],
            Statement::ForIn {
                kind: Some(VariableKind::Const),
                ..
            }
        ));
    }

    #[test]
    fn parses_objects_function_expressions_and_arrows() {
        let program = parse_program(
            "let o = { a: 1, \"b\": 2, c, sum(x, y) { return x + y; } }; \
             let f = function named(n) { return n; }; \
             let g = function (n) { return n * 2; }; \
             let double = x => x * 2; \
             let add = (a, b) => a + b; \
             let empty = () => ({ ok: true }); \
             let block = (a, b) => { return a - b; };",
        )
        .unwrap();
        let Statement::VariableDeclaration { declarations, .. } = &program.body[0] else {
            panic!("expected variable declaration");
        };
        let Some(Expression::Object(properties)) = declarations[0].init.as_ref() else {
            panic!("expected object literal");
        };
        assert_eq!(properties.len(), 4);
        assert_eq!(properties[0].key, "a");
        assert_eq!(properties[1].key, "b");
        assert_eq!(properties[2].value, Expression::Identifier("c".to_string()));
        assert!(matches!(
            properties[3].value,
            Expression::Function {
                name: Some(ref name),
                ..
            } if name == "sum"
        ));

        let Statement::VariableDeclaration { declarations, .. } = &program.body[1] else {
            panic!("expected variable declaration");
        };
        assert!(matches!(
            declarations[0].init.as_ref().unwrap(),
            Expression::Function {
                name: Some(name),
                ..
            } if name == "named"
        ));
        let Statement::VariableDeclaration { declarations, .. } = &program.body[2] else {
            panic!("expected variable declaration");
        };
        assert!(matches!(
            declarations[0].init.as_ref().unwrap(),
            Expression::Function { name: None, .. }
        ));
        let Statement::VariableDeclaration { declarations, .. } = &program.body[3] else {
            panic!("expected variable declaration");
        };
        assert!(matches!(
            declarations[0].init.as_ref().unwrap(),
            Expression::Arrow {
                params,
                body: ArrowBody::Expression(_),
            } if params == &vec!["x".to_string()]
        ));
        let Statement::VariableDeclaration { declarations, .. } = &program.body[4] else {
            panic!("expected variable declaration");
        };
        assert!(matches!(
            declarations[0].init.as_ref().unwrap(),
            Expression::Arrow { params, .. } if params == &vec!["a".to_string(), "b".to_string()]
        ));
        let Statement::VariableDeclaration { declarations, .. } = &program.body[5] else {
            panic!("expected variable declaration");
        };
        assert!(matches!(
            declarations[0].init.as_ref().unwrap(),
            Expression::Arrow {
                body: ArrowBody::Expression(_),
                ..
            }
        ));
        let Statement::VariableDeclaration { declarations, .. } = &program.body[6] else {
            panic!("expected variable declaration");
        };
        assert!(matches!(
            declarations[0].init.as_ref().unwrap(),
            Expression::Arrow {
                body: ArrowBody::Block(_),
                ..
            }
        ));
    }

    #[test]
    fn parses_try_catch_throw_and_switch() {
        let program = parse_program(
            "try { throw new Error(); } catch (e) { log(e); } finally { done(); } \
             try { risky(); } catch { recover(); } \
             switch (x) { case 1: one(); break; case 2: two(); default: other(); }",
        )
        .unwrap();
        let Statement::Try {
            param,
            handler,
            finalizer,
            ..
        } = &program.body[0]
        else {
            panic!("expected try statement");
        };
        assert_eq!(param.as_deref(), Some("e"));
        assert!(handler.is_some());
        assert!(finalizer.is_some());
        assert!(matches!(
            program.body[1],
            Statement::Try {
                param: None,
                handler: Some(_),
                finalizer: None,
                ..
            }
        ));
        let Statement::Switch { cases, .. } = &program.body[2] else {
            panic!("expected switch statement");
        };
        assert_eq!(cases.len(), 3);
        assert!(cases[2].test.is_none());
    }

    #[test]
    fn parses_update_operators_and_unary_extensions() {
        let program =
            parse_program("i++; --j; obj.n += 2; delete obj.x; typeof missing; 'a' in obj;")
                .unwrap();
        assert!(matches!(
            program.body[0],
            Statement::Expression(Expression::Update {
                op: UpdateOp::Increment,
                prefix: false,
                ..
            })
        ));
        assert!(matches!(
            program.body[1],
            Statement::Expression(Expression::Update {
                op: UpdateOp::Decrement,
                prefix: true,
                ..
            })
        ));
        assert!(matches!(
            program.body[3],
            Statement::Expression(Expression::Unary {
                op: UnaryOp::Delete,
                ..
            })
        ));
        assert!(matches!(
            program.body[4],
            Statement::Expression(Expression::Unary {
                op: UnaryOp::Typeof,
                ..
            })
        ));
        assert!(matches!(
            program.body[5],
            Statement::Expression(Expression::Binary {
                op: BinaryOp::In,
                ..
            })
        ));
    }

    #[test]
    fn parses_template_literals() {
        let program = parse_program(
            "let s = `hi ${name}, ${1 + 2 * 3}!`; \
             let plain = `raw`; \
             let nested = `a ${`b ${c}`} d`;",
        )
        .unwrap();
        let Statement::VariableDeclaration { declarations, .. } = &program.body[0] else {
            panic!("expected variable declaration");
        };
        let Some(Expression::Template(parts)) = declarations[0].init.as_ref() else {
            panic!("expected template literal");
        };
        assert_eq!(parts.len(), 5);
        assert!(matches!(&parts[0], TemplatePart::Text(text) if text == "hi "));
        assert!(matches!(
            &parts[1],
            TemplatePart::Expression(Expression::Identifier(name)) if name == "name"
        ));
        assert!(matches!(&parts[2], TemplatePart::Text(text) if text == ", "));
        assert!(matches!(
            &parts[3],
            TemplatePart::Expression(Expression::Binary {
                op: BinaryOp::Add,
                ..
            })
        ));
        assert!(matches!(&parts[4], TemplatePart::Text(text) if text == "!"));

        let Statement::VariableDeclaration { declarations, .. } = &program.body[1] else {
            panic!("expected variable declaration");
        };
        assert!(matches!(
            declarations[0].init.as_ref().unwrap(),
            Expression::Template(parts) if parts == &vec![TemplatePart::Text("raw".to_string())]
        ));

        let Statement::VariableDeclaration { declarations, .. } = &program.body[2] else {
            panic!("expected variable declaration");
        };
        let Some(Expression::Template(parts)) = declarations[0].init.as_ref() else {
            panic!("expected nested template");
        };
        assert!(matches!(&parts[0], TemplatePart::Text(text) if text == "a "));
        assert!(matches!(
            &parts[1],
            TemplatePart::Expression(Expression::Template(_))
        ));
        assert!(matches!(&parts[2], TemplatePart::Text(text) if text == " d"));
    }

    #[test]
    fn parses_new_expressions() {
        let program =
            parse_program("let e = new Error('x'); let o = new Foo.Bar(1, 2).baz; new Thing;")
                .unwrap();
        let Statement::VariableDeclaration { declarations, .. } = &program.body[0] else {
            panic!("expected variable declaration");
        };
        assert!(matches!(
            declarations[0].init.as_ref().unwrap(),
            Expression::New { callee, arguments }
                if matches!(callee.as_ref(), Expression::Identifier(name) if name == "Error")
                    && arguments.len() == 1
        ));
        let Statement::VariableDeclaration { declarations, .. } = &program.body[1] else {
            panic!("expected variable declaration");
        };
        assert!(matches!(
            declarations[0].init.as_ref().unwrap(),
            Expression::Member { object, computed: false, .. }
                if matches!(object.as_ref(), Expression::New { .. })
        ));
        assert!(matches!(
            program.body[2],
            Statement::Expression(Expression::New { .. })
        ));
    }

    #[test]
    fn reports_parse_errors() {
        assert!(parse_program("let = 1;").is_err());
        assert!(parse_program("1 + ;").is_err());
        assert!(parse_program("function (x) {}").is_err());
        assert!(parse_program("for (;;").is_err());
        assert!(parse_program("break 1;").is_err());
        assert!(parse_program("try {}").is_err());
    }
}
