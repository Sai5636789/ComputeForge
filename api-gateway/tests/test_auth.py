"""Auth tests: register, login, refresh, and unauthenticated access."""

import pytest
from django.contrib.auth import get_user_model
from rest_framework.test import APIClient

User = get_user_model()


@pytest.fixture
def client():
    return APIClient()


@pytest.fixture
def user(db):
    return User.objects.create_user(
        username="demo", email="demo@computeforge.local", password="DemoPass123!"
    )


def auth_client(user, password="DemoPass123!"):
    client = APIClient()
    response = client.post(
        "/api/v1/auth/login",
        {"email": user.email, "password": password},
        format="json",
    )
    assert response.status_code == 200
    client.credentials(HTTP_AUTHORIZATION=f"Bearer {response.data['access']}")
    return client


def test_register_returns_tokens(client, db):
    response = client.post(
        "/api/v1/auth/register",
        {
            "email": "new@computeforge.local",
            "username": "newuser",
            "name": "New User",
            "password": "StrongPass123!",
        },
        format="json",
    )
    assert response.status_code == 201
    assert response.data["access"]
    assert response.data["refresh"]
    assert response.data["user"]["email"] == "new@computeforge.local"


def test_register_without_username_derives_it_from_email(client, db):
    """The frontend sends name + email + password only; username is derived."""
    response = client.post(
        "/api/v1/auth/register",
        {
            "email": "nousername@computeforge.local",
            "name": "No Username",
            "password": "StrongPass123!",
        },
        format="json",
    )
    assert response.status_code == 201
    assert response.data["access"]
    login = client.post(
        "/api/v1/auth/login",
        {"email": "nousername@computeforge.local", "password": "StrongPass123!"},
        format="json",
    )
    assert login.status_code == 200


def test_register_rejects_short_password(client, db):
    response = client.post(
        "/api/v1/auth/register",
        {"email": "x@computeforge.local", "username": "x", "password": "short"},
        format="json",
    )
    assert response.status_code == 400


def test_login_ok_and_wrong_password(client, user):
    ok = client.post(
        "/api/v1/auth/login",
        {"email": user.email, "password": "DemoPass123!"},
        format="json",
    )
    assert ok.status_code == 200
    assert ok.data["access"]
    bad = client.post(
        "/api/v1/auth/login",
        {"email": user.email, "password": "wrong-password"},
        format="json",
    )
    assert bad.status_code == 401


def test_refresh_returns_new_access(client, user):
    login = client.post(
        "/api/v1/auth/login",
        {"email": user.email, "password": "DemoPass123!"},
        format="json",
    )
    refresh = client.post(
        "/api/v1/auth/refresh", {"refresh": login.data["refresh"]}, format="json"
    )
    assert refresh.status_code == 200
    assert refresh.data["access"]


def test_jobs_require_auth(client):
    assert client.get("/api/v1/jobs").status_code == 401
    assert client.get("/api/v1/algorithms").status_code == 401
