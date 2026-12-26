Headers
=======

Each header has its own static ``rl_min``.

.. Breathe creates no target for a file, so links to a header need these two
   labels. Each one is the header's compound id in the XML.

.. _rl__core_8h:

rl_core.h
---------

.. doxygenfile:: rl_core.h
   :sections: briefdescription detaileddescription func

.. _rl__buffer_8h:

rl_buffer.h
-----------

.. doxygenfile:: rl_buffer.h
   :sections: briefdescription detaileddescription

Every function in this header, under its own C scope so that nothing is
declared twice.

.. c:namespace-push:: rl_buffer_h

.. doxygenfile:: rl_buffer.h
   :no-link:
   :sections: func

.. c:namespace-pop::
