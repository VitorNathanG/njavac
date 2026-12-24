interface I { Object m(); }
abstract class A { protected Object m() { return "A"; } }
abstract class B extends A { public abstract String m(); }
abstract class C extends B implements I {} // javac: error
class OverriddenByAbstract extends C {
    public String m() { return "Main"; }
    public static void main(String[] args) { I i = new OverriddenByAbstract(); System.out.println(i.m()); }
}
