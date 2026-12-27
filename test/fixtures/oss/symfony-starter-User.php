<?php

declare(strict_types=1);

namespace App\Entity;

use App\Repository\UserRepository;
use Doctrine\DBAL\Types\Types;
use Doctrine\ORM\Mapping as ORM;
use Symfony\Component\Security\Core\User\UserInterface;

/**
 * Entité User avec authentification OAuth GitHub.
 *
 * Cette entité utilise les Property Hooks PHP 8.4 pour une syntaxe moderne.
 * Le User Provider est basé sur `githubId` (pas de mot de passe).
 */
#[ORM\Entity(repositoryClass: UserRepository::class)]
#[ORM\Table(name: '`user`')]
#[ORM\HasLifecycleCallbacks]
class User implements UserInterface
{
    // ===========================================
    // Propriétés avec Property Hooks PHP 8.4
    // ===========================================

    #[ORM\Id]
    #[ORM\GeneratedValue]
    #[ORM\Column]
    private ?int $id = null;

    /**
     * Identifiant GitHub unique (clé d'authentification).
     */
    #[ORM\Column(length: 255, unique: true)]
    public string $githubId {
        get => $this->githubId;
        set => $value;
    }

    /**
     * Nom d'utilisateur GitHub.
     */
    #[ORM\Column(length: 255)]
    public string $username {
        get => $this->username;
        set => trim($value);
    }

    /**
     * Email (normalisé en lowercase).
     */
    #[ORM\Column(length: 255, nullable: true)]
    public ?string $email {
        get => $this->email;
        set => $value !== null ? strtolower(trim($value)) : null;
    }

    /**
     * URL de l'avatar GitHub.
     */
    #[ORM\Column(length: 500, nullable: true)]
    public ?string $avatarUrl = null;

    /**
     * Token d'accès GitHub (pour appels API).
     */
    #[ORM\Column(length: 500, nullable: true)]
    private ?string $githubAccessToken = null;

    /**
     * Rôles de l'utilisateur.
     *
     * @var array<string>
     */
    #[ORM\Column(type: Types::JSON)]
    private array $roles = [];

    /**
     * Embedding vectoriel de l'utilisateur (pour recherche sémantique).
     * Dimension 384 pour le modèle all-MiniLM-L6-v2.
     *
     * @var array<float>|null
     */
    #[ORM\Column(type: 'vector', nullable: true, options: ['dimension' => 384])]
    public ?array $embedding = null;

    /**
     * Date de création.
     */
    #[ORM\Column(type: Types::DATETIME_IMMUTABLE)]
    public \DateTimeImmutable $createdAt {
        get => $this->createdAt;
    }

    /**
     * Date de dernière mise à jour.
     */
    #[ORM\Column(type: Types::DATETIME_IMMUTABLE, nullable: true)]
    public ?\DateTimeImmutable $updatedAt = null;

    // ===========================================
    // Constructeur
    // ===========================================

    public function __construct()
    {
        $this->createdAt = new \DateTimeImmutable();
    }

    // ===========================================
    // Getters pour propriétés privées
    // ===========================================

    public function getId(): ?int
    {
        return $this->id;
    }

    public function getGithubAccessToken(): ?string
    {
        return $this->githubAccessToken;
    }

    public function setGithubAccessToken(?string $token): self
    {
        $this->githubAccessToken = $token;
        return $this;
    }

    // ===========================================
    // Interface UserInterface
    // ===========================================

    /**
     * Identifiant unique pour Symfony Security.
     */
    public function getUserIdentifier(): string
    {
        return $this->githubId;
    }

    /**
     * @return array<string>
     */
    public function getRoles(): array
    {
        $roles = $this->roles;
        // Garantir que chaque utilisateur a ROLE_USER
        $roles[] = 'ROLE_USER';

        return array_unique($roles);
    }

    /**
     * @param array<string> $roles
     */
    public function setRoles(array $roles): self
    {
        $this->roles = $roles;
        return $this;
    }

    public function addRole(string $role): self
    {
        if (!in_array($role, $this->roles, true)) {
            $this->roles[] = $role;
        }
        return $this;
    }

    public function hasRole(string $role): bool
    {
        return in_array($role, $this->getRoles(), true);
    }

    /**
     * Pas de mot de passe avec OAuth.
     */
    public function eraseCredentials(): void
    {
        // Pas de credentials sensibles à effacer
    }

    // ===========================================
    // Lifecycle Callbacks
    // ===========================================

    #[ORM\PreUpdate]
    public function onPreUpdate(): void
    {
        $this->updatedAt = new \DateTimeImmutable();
    }

    // ===========================================
    // Méthodes utilitaires
    // ===========================================

    public function isAdmin(): bool
    {
        return $this->hasRole('ROLE_ADMIN');
    }

    /**
     * Vérifie si l'utilisateur a un embedding calculé.
     */
    public function hasEmbedding(): bool
    {
        return $this->embedding !== null && count($this->embedding) > 0;
    }

    public function __toString(): string
    {
        return $this->username;
    }
}
