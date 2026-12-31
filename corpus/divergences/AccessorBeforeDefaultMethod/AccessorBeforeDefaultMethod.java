interface Named {
    default int access$000(Host host, int value) {
        return value;
    }
}

class Host extends l.Base {
    class Inner {
        int twice() {
            return Host.this.twice(4);
        }
    }
}

public class AccessorBeforeDefaultMethod extends Host implements Named {
    public static void main(String[] args) {
        AccessorBeforeDefaultMethod host = new AccessorBeforeDefaultMethod();
        System.out.println(host.access$000(host, 1));
        System.out.println(host.new Inner().twice());
    }
}
