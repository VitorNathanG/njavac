public class PackageAccessOverride {
    public static void main(String[] args) {
        System.out.println(p.A.call(new p.C()));
    }
}
