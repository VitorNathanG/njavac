interface I {
    default void m() {
    }
}

public class DefaultBesidePackageAccess extends p.A implements I { // error: NJS1001
}
